# The cases of the JavaScript tests of start that are run through `start` (`tests/said_*.rs`)

The cases under `passphrase::` are Linux only: they are about a store that a passphrase locks, and a Mac keeps its secrets in the keychain. A case that says "does nothing as root" needs a folder that cannot be written or listed; run the test program as another user for it.

## test/start-sources.test.js

| Case | Test |
| --- | --- |
| a typed value is remembered only after its target opened | said_sources `passphrase::a_typed_value_is_remembered_only_after_its_target_opened` |
| a WARN in place of UP still remembers, and a target that is not selected is never asked for | said_sources `passphrase::a_warn_in_place_of_up_still_remembers_and_a_target_not_selected_is_never_asked_for` |
| a command in secrets gives the value; a failing one skips the target with its text and nothing is asked | said_sources `a_command_in_secrets_gives_the_value_and_a_failing_one_skips_the_target_with_its_text` |
| Ctrl-C while a credential command runs ends start with Ctrl-C, and no target is opened after it | said_sources `ctrl_c_while_a_credential_command_runs_ends_start_and_no_target_is_opened` |
| a locked store skips only the targets that need it | said_sources `passphrase::a_locked_store_skips_only_the_targets_that_need_it` |
| a store whose keychain cannot be reached skips only the targets that need it | said_sources `a_store_whose_keychain_cannot_be_reached_skips_only_the_targets_that_need_it` |
| the reviewer key: from a command, a failing command, typed and remembered at once, or not set | said_sources `the_reviewer_key_comes_from_a_command_a_failing_command_a_question_or_is_not_set` |
| Ctrl-C in the question ends start with Ctrl-C and leaves raw mode | said_sources `ctrl_c_in_the_question_ends_start` |
| no value in output, log or session | said_sources `passphrase::no_value_is_in_an_output_the_log_or_the_session` |
| two projects ask one at a time | said_sources `two_projects_ask_one_at_a_time` |
| startMany gives one terminal and one store to every project: the passphrase is asked once | said_sources `passphrase::a_start_of_several_projects_asks_the_passphrase_once` |
| --all-projects: the passphrase is asked once for every project, also when one of them is left out | said_sources `passphrase::all_projects_ask_the_passphrase_once_also_when_one_of_them_is_left_out` |
| --all-projects: Ctrl-C at the question of one project ends every project with 0, and none is left out | said_sources `passphrase::all_projects_ctrl_c_at_the_question_of_one_project_ends_every_project_and_none_is_left_out` |
| --all-projects: ${when} is answered, and shop opens | said_sources `passphrase::a_question_of_shop_that_is_open_while_ops_is_left_out_is_answered`, said_sources `passphrase::a_question_of_shop_that_is_asked_after_ops_was_left_out_is_answered` |
| a command of project shop does not get the credential variables of project jira | said_sources `a_command_of_one_project_does_not_get_the_credential_variables_of_another` |
| doctor: a remembered value is used after the passphrase, a name nobody set is FAIL and nothing is asked | no counterpart here: `doctor` is of the part commands |
| doctor: without a terminal a passphrase store is locked, and doctor never makes the store | no counterpart here: `doctor` is of the part commands |
| a stop while a target opens remembers nothing: ${how} | said_sources `passphrase::a_stop_while_a_target_opens_remembers_nothing_with_no_store`, said_sources `passphrase::a_stop_while_a_target_opens_remembers_nothing_with_a_keychain_store`, said_sources `passphrase::a_stop_while_a_target_opens_remembers_nothing_with_a_store_already_unlocked` |
| a ${signal} while a reviewer key's command runs looks up no other reviewer key | said_sources `a_sigint_while_a_reviewer_key_command_runs_looks_up_no_other_reviewer_key`, said_sources `a_sigterm_while_a_reviewer_key_command_runs_looks_up_no_other_reviewer_key` |
| several projects: after Ctrl-C the project that waited for the terminal asks nothing and opens nothing | said_sources `passphrase::after_ctrl_c_the_project_that_waited_for_the_terminal_asks_nothing_and_opens_nothing` |
| a stop while the passphrase is asked ends the question, and nothing more opens | said_sources `passphrase::a_stop_while_the_passphrase_is_asked_ends_the_question_and_nothing_more_opens` |
| a stop while the store is made for a reviewer key makes no store and remembers nothing | said_sources `passphrase::a_stop_while_the_store_is_made_for_a_reviewer_key_makes_no_store_and_remembers_nothing` |
| a start of one project gives its command none of the credential variables of the other inventories | said_sources `a_start_of_one_project_gives_its_command_no_credential_variable_of_the_other_inventories` |
| a target whose secrets were looked up while the stop came is not opened | said_sources `a_target_whose_secrets_were_looked_up_while_the_stop_came_is_not_opened` |
| a stop while the keychain program runs to make the store makes no store and remembers nothing | said_sources `a_stop_while_the_keychain_program_runs_to_make_the_store_makes_no_store` |
| several projects: a project that ends on its own stops the others before anything more of them opens | said_sources `a_project_that_ends_on_its_own_stops_the_others_before_anything_more_of_them_opens` |
| several projects: Ctrl-C typed at a question opens nothing more in any project | said_sources `passphrase::ctrl_c_typed_at_a_question_opens_nothing_more_in_any_project` |
| several projects: a project that begins to end on its own stops the others before its clean-up ends | said_sources `passphrase::a_project_that_begins_to_end_on_its_own_stops_the_others_before_its_clean_up_ends` (does nothing as root) |
| a start of one project gives its command no variable of the valid default inventory when the projects folder cannot be listed | said_sources `a_start_gives_its_command_no_variable_of_the_default_inventory_when_the_projects_folder_cannot_be_listed` (does nothing as root) |
| doctor of one project gives its command and its store none of the credential variables of another project | no counterpart here: `doctor` is of the part commands |
| a start of several projects gives its shared store none of the credential variables of a project it does not run | said_sources `a_shared_store_gets_none_of_the_credential_variables_of_a_project_that_is_not_run` |

## test/start-logs.test.js

| Case | Test |
| --- | --- |
| start creates the logs folder with mode 0700 and writes the audit log there | said_logs `start_creates_the_logs_folder_with_mode_0700_and_writes_the_audit_log_there` |
| start sets mode 0700 on a logs folder that already exists with a looser mode | said_logs `start_sets_mode_0700_on_a_logs_folder_with_a_looser_mode` |
| old layout: only audit.log in the session folder becomes the current log | said_logs `old_layout_only_audit_log_in_the_session_folder_becomes_the_current_log` |
| old layout: only audit.log.1 becomes a rotated file stamped with its modification time | said_logs `old_layout_only_audit_log_1_becomes_a_rotated_file_stamped_with_its_time` |
| old layout: both and no new log yet give a rotated file and the current log | said_logs `old_layout_both_and_no_new_log_give_a_rotated_file_and_the_current_log` |
| old layout: both and a new log already there give two rotated files and keep the new log | said_logs `old_layout_both_and_a_new_log_give_two_rotated_files_and_keep_the_new_log` |
| the session folder is emptied of everything, so a folder named audit.log in it is removed | said_logs `the_session_folder_is_emptied_of_a_folder_named_audit_log_too` |
| a log over the limit at start is rotated into the logs folder | said_logs `a_log_over_the_limit_at_start_is_rotated_into_the_logs_folder` |
| during a session the log is rotated, at most five old files stay, and every call is shown once and in order | said_logs `during_a_session_the_log_is_rotated_and_every_call_is_shown_once_and_in_order` |

## test/start-lines.test.js

| Case | Test |
| --- | --- |
| the table: a header, one row for each line of a target, a late OPENING row, and the summary before the session lines | said_lines `the_table_has_a_header_a_row_for_each_line_a_late_opening_row_and_the_summary_before_the_session_lines` |
| the summary counts the rows on the screen: a target that opened with only a WARN row is with a warning | said_lines `the_summary_counts_a_target_that_opened_with_only_a_warn_row_as_with_a_warning` |
| a kind whose open throws: a SKIPPED row with a fixed text for each of its targets, in the log too, then the run ends with the error | said_lines `a_kind_whose_open_panics_skips_each_of_its_targets_with_a_fixed_text_and_the_run_ends` |
| a kind that throws once its target is UP: that target keeps its UP row, each later one of its kind is SKIPPED | no counterpart: the notes of an opened target are a list by their type |
| a target that opens before openingMs has no OPENING row, and no description means no DESCRIPTION column | said_lines `a_target_that_opens_before_the_opening_time_has_no_opening_row_and_no_description_no_column` |
| an ssh target and a Kubernetes target with a tunnel show their OPENING rows at once; one without a tunnel does not | said_lines `an_ssh_target_and_a_cluster_with_a_tunnel_show_their_opening_rows_at_once` |
| with --log-format there is no table: log lines, OPENING without the connection, UP with the description and the count | said_lines `with_a_log_format_there_is_no_table_and_no_line_names_the_connection` |
| several projects: one table with PROJECT/TARGET names, one summary for the whole run, before the session lines | said_lines `several_projects_have_one_table_and_one_summary_before_the_session_lines` |
| a stop while a target opens ends the table without a summary, and nothing opened keeps its old text | said_lines `a_stop_while_a_target_opens_ends_the_table_without_a_summary` |
| a project that fails after the others finished their part ends the table without a summary | said_lines `a_project_that_fails_after_the_others_finished_ends_the_table_without_a_summary` (does nothing as root) |
| --all-projects with one project that opens: the one hint for every project, and none of its own | said_lines `all_projects_with_one_project_that_opens_give_the_one_hint_for_every_project` |

## test/refused-start.test.js

| Case | Test |
| --- | --- |
| one DOWN line with a fixed reason: the call that meets the refusal, then health rounds and calls add none, and no UP | said_refused `one_down_line_with_a_fixed_reason_and_no_up` |
| later calls are refused at once: the fixed text, audited as target down with the reason, no call_start, nothing sent | said_refused `later_calls_are_refused_at_once_and_nothing_is_sent` |
| session.json after the refusal: state down and the reason, everything else as before, and mcp-tools.json still read | said_refused `session_json_after_the_refusal_has_state_down_and_the_reason_and_the_rest_as_before` |
| a ping that meets the refusal: one DOWN line, also when the target was already down for another reason | said_refused `a_ping_that_meets_the_refusal_gives_one_down_line_also_after_another_reason` |
| a basic login answered 401 after the open is refused with the same reason | said_refused `a_basic_login_answered_401_after_the_open_is_refused_with_the_same_reason` |
| nothing is renewed, asked or run again: a token from a command, from a typed answer and from the store | said_refused `nothing_is_asked_or_run_again_for_a_token_from_a_command_a_typed_answer_or_the_store` |
| no line, record or answer holds the token or the name of its variable | said_refused `no_line_record_or_answer_holds_the_token_or_the_name_of_its_variable` |
| the core: a refusal before the session is written is kept, a reason outside the list and a target not open do nothing, and a refusal comes once | said_refused `a_refusal_before_the_session_is_kept_and_it_comes_once` |
| the core: a refusal after the stop writes no line and no file | said_refused `a_refusal_after_the_stop_writes_no_line_and_no_file` |
| the core: a refusal while the session is written, before or after session.json, makes the record, the file, the item and one DOWN line agree | said_refused `a_refusal_while_the_session_is_written_makes_record_file_and_one_down_line_agree`; not its part at the start of the log follower: no test can act at that moment from outside |

## test/refused-many.test.js

| Case | Test |
| --- | --- |
| several projects: a refusal during the wait for the other projects gets one DOWN line, not a second one when the wait ends | said_refused `a_refusal_during_the_wait_for_the_other_projects_gets_one_down_line` |
| several projects: a refusal kept from the open is in the log also when a stop comes during the wait | said_refused `a_refusal_kept_from_the_open_is_in_the_log_also_when_a_stop_comes_during_the_wait` |
| several projects: a reconnect asked during the wait waits for every project, so the DOWN line kept comes before it | said_refused `a_reconnect_asked_during_the_wait_waits_so_the_down_line_comes_before_it` |

## test/output-limit-start.test.js

| Case | Test |
| --- | --- |
| start records the limit of each target from its own inventory, and a full answer at the largest setting reaches the agent | said_protect `start_records_the_limit_of_each_target_and_a_full_answer_at_the_largest_reaches_the_agent` |

## test/rules-history-start.test.js

| Case | Test |
| --- | --- |
| start writes one record for every target of the inventory, opened or not, and the call entries name its ids | said_logs `start_writes_one_record_for_every_target_of_the_inventory_and_the_call_entries_name_its_ids` |
| a rules history that cannot be written is one WARN, and the start goes on | said_logs `a_rules_history_that_cannot_be_written_is_one_warn_and_the_start_goes_on` |

## test/call-start.test.js

| Case | Test |
| --- | --- |
| the direct path writes call_start before the program runs, and the end entry has the same callId | said_calls `the_direct_path_writes_call_start_before_the_program_runs_with_the_call_id_of_the_end` |
| a refused call on the direct path writes no call_start but has a callId of its own | said_calls `a_refused_call_on_the_direct_path_writes_no_call_start_but_has_a_call_id_of_its_own` |
| the call_start of the direct path has the review, from and client, as the end entry has them | said_calls `the_call_start_of_the_direct_path_has_the_review_the_address_and_the_client` |
| a call_start that cannot be written is reported on stderr as any audit entry, and the call still runs | said_calls `a_call_start_that_cannot_be_written_is_said_as_any_entry_and_the_call_still_runs` |
| a direct call that has not ended shows STARTED in ksproxy log, and one line once it ends | said_calls `a_direct_call_that_has_not_ended_has_its_call_start_only` |
| a decision that names no rule of the target, with no trace: the entries have rulesVersion and no ruleAt | said_calls `a_decision_that_names_no_rule_of_the_target_gives_entries_with_a_version_and_no_place` |
| the brokered path writes call_start before perform runs, and the end entry has the same callId | said_calls `the_brokered_path_writes_call_start_before_perform_with_the_call_id_of_the_end` |
| the end entry of a brokered call carries httpStatus when the result has a whole number from 100 to 599, and no other | said_calls `the_end_entry_carries_the_http_status_of_a_result_from_100_to_599_and_no_other` |
| a refused brokered call, or one the session stopped before it ran, writes no call_start but has a callId of its own | said_calls `a_refused_brokered_call_or_one_stopped_before_it_ran_writes_no_call_start` |
| the call_start of the brokered path has the review, from and client | said_calls `the_call_start_of_the_brokered_path_has_the_review_the_address_and_the_client` |
| a brokered call refused after it started carries the callId of its call_start | said_calls `a_brokered_call_refused_after_it_started_carries_the_call_id_of_its_call_start` |
| a brokered call that has not ended shows STARTED in ksproxy log, and one line once it ends | said_calls `the_brokered_path_writes_call_start_before_perform_with_the_call_id_of_the_end` (the entry); no counterpart here: `ksproxy log` and `ksproxy status` are of the part commands; the line of an entry is among the recorded answers of the part wire |
| the log line shows a call_start as a call with the status STARTED and no duration | no counterpart here: `ksproxy log` and `ksproxy status` are of the part commands; the line of an entry is among the recorded answers of the part wire |
| ksproxy log shows a call_start only when no call with its callId was read, and --denied, --from, --json and -n work on it | no counterpart here: `ksproxy log` and `ksproxy status` are of the part commands; the line of an entry is among the recorded answers of the part wire |
| ksproxy status counts the calls of the session, and no call_start | no counterpart here: `ksproxy log` and `ksproxy status` are of the part commands; the line of an entry is among the recorded answers of the part wire |
| ksproxy log pairs a call_start in a rotated file with its end in a newer file | no counterpart here: `ksproxy log` and `ksproxy status` are of the part commands; the line of an entry is among the recorded answers of the part wire |

## test/broker-start.test.js

| Case | Test |
| --- | --- |
| the fixture is a brokered kind that meets the contract | no counterpart: the trait `Kind` is the contract |
| the secret stays in the memory of start: not in any file, log line, audit entry, reply or child environment | said_broker `the_secret_stays_in_the_memory_of_start` |
| an allowed call runs and an unlisted one is refused, each audited once and by start, and printed live | said_broker `an_allowed_call_runs_and_an_unlisted_one_is_refused_each_audited_once_and_printed_live` |
| an audit entry start cannot write is reported on its terminal and the answer is unchanged | said_broker `an_audit_entry_that_start_cannot_write_is_said_and_the_answer_is_unchanged` (does nothing as root) |
| the mcp side checks the arguments and the target, and audits each of its own refusals once | said_broker `the_mcp_side_checks_the_arguments_and_the_target_and_audits_each_refusal_once` |
| perform: failures are refusals with the fixed text, and the limits on time and output hold | said_broker `perform_failures_are_refusals_with_the_fixed_text_and_the_limits_of_time_and_output_hold` |
| a reviewed brokered call goes through the review service in start, with the same checks on the words | said_broker `a_reviewed_brokered_call_goes_through_the_review_service_with_the_same_checks_on_the_words` |
| a missing or empty variable, or an unreadable or empty token file, skips the target with the stated line | said_broker `a_missing_or_empty_variable_or_a_token_file_that_cannot_be_used_skips_the_target` |
| a secret shorter than 8 characters gets no warning, and neither its value nor its length shows | said_broker `a_secret_shorter_than_8_characters_gets_no_warning_and_neither_it_nor_its_length_shows` |
| start trusts only its own memory: a target added or widened in session.json gains nothing | said_broker `start_trusts_only_its_own_memory_a_target_added_or_widened_in_session_json_gains_nothing` |
| a local process talking to the call socket directly gets only what a rule allows | said_broker `a_local_process_that_talks_to_the_call_socket_gets_only_what_a_rule_allows` |
| every way of stopping closes the call server and removes the socket | said_broker `every_way_of_stopping_closes_the_call_service_and_removes_the_socket` |
| a call in flight ends as a refusal when the session stops, and does not hold the stop back | said_broker `a_call_in_flight_ends_as_a_refusal_when_the_session_stops_and_does_not_hold_the_stop_back` |
| list_targets and status show a brokered target down when the call socket is gone | said_broker `list_targets_shows_a_brokered_target_down_when_the_call_socket_is_gone` |
| the health loop asks the kind's probe with the secret, and reports DOWN and UP | said_broker `the_health_round_asks_the_probe_with_the_secret_and_says_down_and_up` |
| a call service that cannot start leaves the brokered targets down, with a warning | said_broker `a_call_service_that_cannot_start_leaves_the_brokered_targets_down_with_a_warning` |
| a stop that arrives while the call service starts closes it and writes no session | no counterpart: no test can act at that moment from outside |
| a call socket path that is too long stops the start before anything opens | said_broker `a_call_socket_path_that_is_too_long_stops_the_start_before_anything_opens` |
| without a usable call socket path the mcp side refuses and reports the target down | said_broker `without_a_usable_call_socket_path_the_mcp_side_refuses_and_reports_the_target_down` |
| a stale call socket left by a killed run is not sent an ssh -O exit | said_broker `a_stale_call_socket_is_sent_no_exit` |

## test/protect-start.test.js

| Case | Test |
| --- | --- |
| protect is recorded in the session, and a plain folder gets no warning | said_protect `protect_is_recorded_in_the_session_and_a_plain_folder_gets_no_warning` |
| a target without protect has no protect in the session and no warning | said_protect `a_target_without_protect_has_no_protect_in_the_session_and_no_warning` |
| secret-looking names at the top of the folder get no line, and a call that names one is still refused | said_protect `secret_looking_names_at_the_top_get_no_line_and_a_call_that_names_one_is_refused` |

## test/review-start.test.js

| Case | Test |
| --- | --- |
| 1. only the reviewed target with a key carries review: true, nothing secret reaches the session folder, and the socket is private | said_review `only_the_reviewed_target_with_a_key_has_review_and_nothing_secret_is_in_the_session_folder` |
| 2. the log names the reviewer of web1 and says why review is off on web2 | said_review `the_log_names_the_reviewer_of_web1_and_says_why_review_is_off_on_web2` |
| 3. an unlisted command on web1 is approved by the model, which gets the key and only the policy, target and command | said_review `an_unlisted_command_is_approved_by_the_model_which_gets_the_key_and_only_what_it_judges` |
| 4. an unlisted command on web2, whose key is missing, is refused without asking the model | said_review `an_unlisted_command_on_a_target_whose_key_is_missing_is_refused_without_the_model` |
| 5. after the stop the socket is gone and asking it answers review not available | said_review `after_the_stop_the_socket_is_gone_and_asking_it_answers_review_not_available` |
| 6. no socket is created when no opened target has review | said_review `no_socket_is_made_when_no_opened_target_has_review` |
| 7. a review service that cannot start turns review off with a warning and the session still starts | said_review `a_review_service_that_cannot_start_turns_review_off_with_a_warning` |
| 8. no child process of the session gets the key: not ssh, not the cluster proxy, not the command | said_review `no_child_of_the_session_gets_the_key` |
| 9. a reviewed local target records its programs, is reviewed as local, and its command never gets the key | said_review `a_reviewed_local_target_records_its_programs_and_its_command_never_gets_the_key` |
| a reviewer without keyEnv is asked without an authorization header | said_review `a_reviewer_without_a_key_name_is_asked_without_an_authorization_header` |
| an empty key variable counts as not set | said_review `an_empty_key_variable_counts_as_not_set` |
| every way of stopping closes the review server and removes the socket | said_review `every_way_of_stopping_closes_the_review_service_and_removes_the_socket` |
| a stop does not wait for a model call in flight, and that call is cut off | said_review `a_stop_does_not_wait_for_a_model_call_in_flight_and_that_call_is_cut_off` |
| a stop that arrives while the review service starts closes it and writes no session | no counterpart: no test can act at that moment from outside |
| a stale review socket left by a killed run is not sent an ssh -O exit and does not stop the next start | said_review `a_stale_review_socket_is_sent_no_exit_and_does_not_stop_the_next_start` |

## test/projects-hints.test.js

| Case | Test |
| --- | --- |
| checkCommand names the project when there is one | no counterpart here: a function of the part base |
| the refusals that ask the user to run a command name the project; the default keeps its text | no counterpart here: the refusals of the kinds, of the parts ssh and local |
| a local call through a project whose folder is no longer acceptable tells the agent the check command of that project | said_projects `a_call_of_a_project_whose_folder_is_no_longer_acceptable_names_the_check_command_of_that_project` |
| check with --project after the kind says where the flag goes, in both spellings | no counterpart here: `ksproxy check` and the usage are of the part commands |
| the usage error of check shows the project flag, and the usage says status shows every live session | no counterpart here: `ksproxy check` and the usage are of the part commands |

## test/projects-secrets.test.js

| Case | Test |
| --- | --- |
| a local target never opens on a folder that holds a file another inventory file names, and check says the same | said_projects `a_local_target_never_opens_on_a_folder_that_holds_a_file_another_inventory_file_names` |
| the session of a local target records the files that every inventory file names, so a call can never reach them | said_projects `the_session_of_a_local_target_records_the_files_that_every_inventory_file_names` |
| another inventory file that cannot be read or is not JSON skips every local target of this start; check refuses the same way | said_projects `another_inventory_file_that_cannot_be_read_skips_every_local_target_of_this_start` |
| otherSecretFiles keeps what secretFiles of each kind gives for the other files, as absolute paths | no counterpart here: a case of a function of the parts inventory and base (inventory/CASES.md) |
| a secret file named only in projects/default.json is in everySecretFile, for the default and for a project | no counterpart here: a case of a function of the parts inventory and base (inventory/CASES.md) |
| the extra CA files of this inventory and of every other file are among the files that no local target may reach | no counterpart here: a case of a function of the parts inventory and base (inventory/CASES.md) |
| ksproxy check refuses a local folder that holds an extra CA file of this inventory or of another one | no counterpart here: `ksproxy check` and the usage are of the part commands |

## test/projects-ports.test.js

| Case | Test |
| --- | --- |
| two projects whose files name the same proxyPort, started at the same moment: neither opens the cluster | said_projects `two_projects_that_name_one_proxy_port_started_at_the_same_moment_open_neither_cluster` |
| after the proxy of a running project died, another project with that port is refused, by the file and by the live session | said_projects `after_the_proxy_of_a_running_project_died_another_project_with_that_port_is_refused` |
| a tunnel.localPort named in another file is refused the same way, in both directions; a free cluster opens | said_projects `a_tunnel_port_named_in_another_file_is_refused_the_same_way_in_both_directions` |
| another inventory file that cannot be read or is not JSON refuses every cluster of this start; the other targets open | said_projects `another_inventory_file_that_cannot_be_read_refuses_every_cluster_and_the_other_targets_open` |
| another inventory file that is a named pipe, a device or over 4 MiB is refused at once, and the refusals say why | no counterpart here: a case of a function of the parts inventory and base (inventory/CASES.md) |
| a default user with one inventory file opens the cluster as before: no projects folder, no other session | said_projects `a_default_user_with_one_inventory_file_opens_the_cluster_as_before` |
| otherInventories reads every other file as JSON, skips its own and the missing ones, and stops at the first it cannot read | no counterpart here: a case of a function of the parts inventory and base (inventory/CASES.md) |
| usedPorts takes the integer ports of the kind from every other file and every other live session, the first place wins | no counterpart here: a case of a function of the parts inventory and base (inventory/CASES.md) |
| usedPorts takes the integer ports of the port forwards of another live session too; portTaken says them, and every port while a file cannot be read | no counterpart here: a case of a function of the parts inventory and base (inventory/CASES.md) |
| projectNames gives the default first when inventory.json exists, then the project files by name, whatever the project of the env | no counterpart here: a case of a function of the parts inventory and base (inventory/CASES.md) |
| projectNames with no project file, or with a projects folder that cannot be read | no counterpart here: a case of a function of the parts inventory and base (inventory/CASES.md) |
| isProjectFolder is true for the default and for a project that has a folder of its own, as liveSessions finds it | no counterpart here: a case of a function of the parts inventory and base (inventory/CASES.md) |
| init picks for the cluster sample the first ports from its own upward that no other file or live session uses | no counterpart here: a case of a function of the parts inventory and base (inventory/CASES.md) |
| without other files init writes the sample ports as before | no counterpart here: a case of a function of the parts inventory and base (inventory/CASES.md) |
