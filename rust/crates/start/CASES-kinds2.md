# The sessions with a kind, the second half: which test holds which JavaScript case

The cases that run `start` of kind-live, kinds-echo, kube-from-file, trust-start, the mcp files and the tunnel files of
redis and http. Every case runs the real `start` of this crate, with made-up programs and servers on this machine. What
a case of `ksproxy check`, `doctor` or `secrets` shows is not here: those commands are not part of this crate.

The stdio stand-in of an MCP server is that of ksp-mcpkind, built here as the example `mcp_stand_in` (a link to it in
`examples/`); `cargo test -p ksp-start` builds it, a run of one test target alone does not.

| JavaScript file | Rust file | Not ported, and why |
| --- | --- | --- |
| kind-live, kinds-echo | `tests/kinds2_live.rs` | |
| kube-from-file | `tests/kinds2_kube.rs` | |
| trust-start | `tests/kinds2_trust.rs` | two cases give `start` a `tls` module of the test (a Node without `setDefaultCACertificates`; an error of the module that is no refusal). Rust has no such module |
| mcp-start | `tests/kinds2_mcp.rs`, `tests/kinds2_mcp_remote.rs` | `check`, `doctor` |
| mcp-verbose-start | `tests/kinds2_mcp_verbose.rs` | `activityText` (of the kind) and `connectors` (a table that Rust does not have) |
| mcp-all, mcp-direct, mcp-wide | `tests/kinds2_mcp_serve.rs` | the half of one case that asks the listener of `/p/NAME/mcp` (it needs the handler of `expose`) |
| mcp-oauth-start | `tests/kinds2_mcp_oauth.rs` | `doctor`; the cases that call the kind are in ksp-mcpkind (`tests/kind_oauth.rs`) |
| redis-tunnel, http-tunnel | `tests/kinds2_tunnels.rs` | `doctor`. There is no tunnel file of kafka |

Where a case differs from the JavaScript one:

- trust-start: the extra CAs of a process are set once, so each case runs this test program again, in a process of its
  own. The certificates are fixed ones (`tests/kinds2_data/cas.json`). A store of the system that cannot be read is made
  with `SSL_CERT_FILE`.
- mcp-start, plain http to another host: the address is `0.0.0.0`, not `[::ffff:127.0.0.1]`, which a machine without
  IPv6 cannot reach.
- mcp-oauth-start: a token that is due is one of 2 seconds, or a kind whose `renew_before` is two hours, set before the
  start and not during it.

## What a kind hands from its open to its calls

| Kind | Test that shows it arrives |
| --- | --- |
| mcp, a server that is a command and a remote one (the client and the tool list) | `a_full_call_in_each_era_...`, `a_remote_server_in_each_era_...`; health: `a_hostile_server_...`, `of_a_modern_server_...`; hiding: `a_secret_its_json_form_...`, `a_token_renewed_for_a_call_is_hidden_...` |
| kube (the proxy and `fileRoots`) | `a_session_runs_create_configmap_...` |
| redis, http, elasticsearch, rabbitmq through a tunnel | `a_tunnelled_redis_target_...`, `a_tunnelled_target_of_each_http_kind_...` |
| echo | `a_start_with_the_flag_of_echo_...` |

## The cases

### tests/kinds2_kube.rs

- `a_session_runs_create_configmap_with_a_file_and_a_folder_inside_file_roots_and_refuses_one_outside`

### tests/kinds2_live.rs

- `without_a_terminal_the_message_names_the_flags_of_the_kinds_that_have_one`
- `all_and_the_picker_open_a_target_of_a_kind_without_a_flag_and_the_flags_of_others_leave_it_out`
- `a_stop_ends_an_open_that_waits_and_a_said_line_is_whole_and_cleaned_on_stderr_only`
- `a_kind_that_keeps_say_speaks_later_from_a_probe_on_stderr_and_never_in_the_log`
- `a_start_with_the_flag_of_echo_opens_it_after_the_others_a_call_prints_the_words_and_it_closes`
- `a_name_of_echo_that_is_not_there_is_refused_and_all_opens_echo_too`

### tests/kinds2_mcp.rs

- `a_full_call_in_each_era_the_tools_exported_the_call_audited_and_a_refused_call_never_sent`
- `no_other_variable_of_start_reaches_a_server`
- `of_500_tools_at_most_200_a_target_are_exported_in_the_rule_order_with_safe_definitions`
- `a_hostile_server_never_stops_start_or_another_target_and_its_secret_reaches_nothing`
- `with_several_projects_the_picker_offers_mcp_targets_and_each_reaches_its_own_server`
- `a_blocked_call_is_refused_and_never_sent_a_blocked_tool_is_not_exported_and_the_agent_is_told`
- `the_count_of_a_row_is_the_number_of_tools_that_the_agent_gets_after_the_cut_of_the_session`
- `while_the_table_runs_a_line_of_a_server_is_cut_at_the_width_and_the_reason_is_not`
- `with_several_projects_a_line_of_a_server_is_cut_while_the_table_runs_for_another_one`

### tests/kinds2_mcp_oauth.rs

- `the_first_start_logs_in_through_the_browser_and_a_second_one_only_uses_the_login`
- `with_v_the_requests_of_an_oauth_target_are_lines_and_none_holds_a_token_or_the_address`
- `on_a_narrow_terminal_a_line_of_the_login_that_the_owner_acts_on_is_never_cut`
- `under_a_log_format_without_command_the_lines_of_the_login_come_in_the_default_format`
- `without_a_terminal_a_target_that_needs_a_login_is_skipped_and_nothing_is_opened_or_registered`
- `the_opener_gets_the_address_alone_and_no_credential_variable`
- `the_opener_gets_no_credential_variable_of_another_project_or_of_another_inventory_file`
- `of_several_projects_one_login_runs_at_a_time_each_named_by_project_and_target`
- `every_request_of_the_login_and_of_its_server_goes_through_the_fetch_of_the_kind`
- `a_stop_while_the_login_waits_for_the_browser_ends_the_start_and_nothing_is_remembered`
- `a_login_that_cannot_be_remembered_is_said_on_the_terminal_and_the_target_is_up`
- `while_open_a_call_renews_first_when_due_a_401_renews_once_and_a_refused_renewal_ends_the_login`
- `a_renewal_refused_at_a_header_ends_the_login_and_the_request_is_not_sent`
- `a_403_insufficient_scope_names_the_scopes_and_the_target_stays_up`
- `a_renewed_token_is_hidden_in_what_the_agent_sees`
- `a_token_renewed_for_a_call_is_hidden_in_its_result_in_every_form_and_never_reaches_the_log`
- `no_part_of_a_login_is_shown_or_written_in_the_clear`
- `two_targets_with_the_same_url_are_two_logins_and_a_changed_url_makes_a_new_login`
- `a_remembered_login_that_the_server_refuses_leads_to_a_new_login_or_to_not_logged_in`
- `a_renewal_that_fails_without_a_refusal_at_start_skips_the_target_no_browser_the_login_kept`
- `a_token_address_out_of_reach_at_start_is_said_as_such`
- `a_renewal_that_works_and_a_401_that_stays_is_not_logged_in_without_a_terminal`
- `a_lock_of_another_live_process_at_start_skips_the_target_with_the_reason_of_the_renewal`
- `a_renewal_that_failed_and_then_a_refused_one_end_the_login`
- `a_login_refused_while_open_gives_one_down_line_a_down_record_and_later_calls_refused_at_once`
- `after_a_login_is_refused_nothing_is_renewed_asked_opened_or_read_through_three_health_rounds`

### tests/kinds2_mcp_remote.rs

- `a_remote_server_in_each_era_the_token_sent_in_a_header_only_and_hidden_in_every_answer`
- `a_remote_server_over_plain_http_to_another_host_start_says_nothing_about_it`
- `a_secret_in_the_path_or_the_query_of_an_address_reaches_no_file_log_terminal_or_answer`
- `a_secret_its_json_form_and_the_base64_of_basic_auth_across_a_clip_edge_reach_no_answer_or_description`

### tests/kinds2_mcp_serve.rs

- `many_list_targets_at_once_do_not_make_a_real_start_refuse_a_call`
- `a_call_that_start_carries_out_goes_on_there_when_the_server_stops`
- `a_session_through_start_has_the_tools_listed_and_announced_and_each_call_routed_to_mcp_call`
- `each_project_lists_and_routes_only_its_own_tools`
- `no_marker_secret_is_in_the_terminal_the_log_the_session_files_or_any_answer`

### tests/kinds2_mcp_verbose.rs

- `a_line_for_each_request_to_a_remote_and_a_local_server_with_status_time_and_outcome`
- `of_a_modern_server_the_health_check_is_server_discover_and_a_404_is_a_down_row`
- `start_without_v_prints_no_line_of_a_request`
- `no_url_header_token_argument_answer_or_server_error_text_is_in_a_line_and_no_line_in_a_file`
- `a_reconnect_prints_its_requests_in_the_terminal_of_start_like_the_others`
- `with_several_projects_the_name_of_a_line_is_project_and_target`
- `under_log_format_the_request_is_the_command_and_json_gives_an_object_of_the_line`

### tests/kinds2_trust.rs

- `start_trusts_the_files_of_the_inventory_once_says_so_first_and_keeps_them_from_the_agent`
- `files_of_the_flag_come_after_those_of_the_inventory_one_in_both_once_and_are_protected`
- `each_trust_line_is_cleaned_for_the_terminal`
- `a_bad_file_stops_start_before_anything_opens_with_its_text`
- `a_store_of_the_system_that_cannot_be_read_stops_start_after_the_lines_of_the_files`
- `a_local_folder_that_holds_a_file_of_the_inventory_is_not_opened`
- `a_local_folder_that_holds_a_file_of_the_flag_is_not_opened`
- `a_second_start_in_one_process_refuses_a_second_set_of_extra_cas`
- `start_all_trusts_the_files_of_every_project_and_of_the_flag_once_before_any_session`
- `a_start_of_several_projects_cleans_each_trust_line_as_start_does`
- `a_bad_file_of_one_project_stops_start_all_before_any_session`

### tests/kinds2_tunnels.rs

- `a_tunnelled_redis_target_has_the_trial_then_calls_and_nothing_of_the_route_is_shown`
- `a_tunnelled_target_of_each_http_kind_has_the_trial_then_calls_and_nothing_of_the_route_is_shown`
- `a_trial_that_fails_skips_the_target_with_the_layer_the_route_or_the_service`
