# The cases of the JavaScript tests of the part mcpkind

`answers` means the recorded answers of the Node version (`src/rules/tests.rs` and the like, by module). `random` is `tests/random.rs`: random targets and calls from raw JSON text, decided by Node (`tests/random/decide.mjs`).

## test/mcp-rules.test.js (rules)

| Case | Covered by |
| --- | --- |
| rules: a tool name or an object with tool and arguments; every refusal of the inventory | answers: `the_inventory_checks_answer_as_node` |
| allow: a regex value with a group that turns on the flag i is refused where validateRule refuses it | answers: `the_inventory_checks_answer_as_node`; the engine takes the group (rust/DIFFERENCES.md) |
| pinned arguments: names as in rules, values a string, a number or a boolean | answers: `the_inventory_checks_answer_as_node` |
| readCall: the call is an object of tool and arguments, nothing else | answers: `the_calls_answer_as_node`; `read_call_refuses_what_is_too_deep_or_too_large` |
| decideCall: every rule form and value form, pinned arguments and prototype keys | answers: `the_calls_answer_as_node`, `the_matching_of_rules_answers_as_node`; random |
| sortedJson, describeRule, describeRules and regexWarnings | answers: `the_texts_of_rules_answer_as_node`; `sorted_json_is_cut` |

## test/mcp-block.test.js (rules)

| Case | Covered by |
| --- | --- |
| checkMcpBlock: the forms of an allow rule, and every refusal of the inventory | answers: `the_inventory_checks_answer_as_node` |
| decideCall: a block rule wins over a rule that allows the call and over an empty list; the form checks come first | answers: `the_calls_answer_as_node`; random |
| decideCall: a block rule wins over a pinned argument given another value, judged on the arguments that would be sent | answers: `the_calls_answer_as_node`; random |
| decideCall: the block list sees the pinned arguments added | answers: `the_calls_answer_as_node`; random |
| a block rule matches every call that the same rule matches as an allow rule | random; `a_dead_rule_warning_is_only_given_for_a_rule_that_no_call_passes` |
| which side a block rule takes for each form of an argument | answers: `the_matching_of_rules_answers_as_node`; `a_block_value_is_read_as_a_server_may_read_it` |
| a slow pattern, a value longer than 1000 characters and a pattern that cannot be tried count as matching | `a_block_rule_that_is_too_long_or_cannot_be_tried_counts_as_matching`; answers |
| only narrower (a): without block, or with [], every decision is as before | `a_block_list_only_narrows_what_is_allowed` |
| only narrower (b): with block, a call is refused with the block text or decided as without it | `a_block_list_only_narrows_what_is_allowed` |
| mcpBlockWarnings: the slow values of block rules, then the allow rules a block rule makes dead, only when sure | answers: `the_texts_of_rules_answer_as_node` |
| a dead-rule warning is never given for an allow rule that a call can pass | `a_dead_rule_warning_is_only_given_for_a_rule_that_no_call_passes` |
| blocksTool, exportTools and the kind: a tool that a bare rule blocks is not exported, and the agent is told | answers: `the_matching_of_rules_answers_as_node`; the kind: `a_blocked_tool_is_not_exported_and_the_record_holds_a_block_list_that_is_not_empty` |
| forms a block rule does not see | `forms_a_block_rule_does_not_see` |
| list_targets gives block for an mcp target only when its list is not empty | the record: `a_blocked_tool_is_not_exported_and_the_record_holds_a_block_list_that_is_not_empty`; `list_targets` is of the part agent |

## test/mcp-rules.test.js (pin, answer, export)

| Case | Covered by |
| --- | --- |
| pinning: every form R10 accepts | `every_form_that_is_accepted`; answers: `pin_problem_answers_as_node`; random: `tests/pin.rs` |
| pinning: every form R10 refuses, failing closed on options it does not know | `every_form_that_is_refused`; answers: `pin_problem_answers_as_node`; random: `tests/pin.rs` |
| answerOf: every part, every failure, isError, and the byte limit | answers: `answer_of_answers_as_node`; `a_cut_never_splits_a_character`; `structured_content_that_is_deep` |
| answerOf: each form of a secret is hidden before a server text is clipped, so the clip never shows a piece of it | answers: `answer_of_answers_as_node`; `a_text_of_the_server_is_hidden_before_it_is_cleaned_and_clipped` |
| exportTools: what a rule names and the server lists, every reason a tool is not exported, and the notes | answers: `the_export_answers_as_node` |
| exportTools: a hidden character in a key or a value of the schema keeps the tool out; description and title are cleaned | answers: `the_export_answers_as_node`; `hidden_characters_are_those_of_node` |
| exportTools: a number of the schema whose decimal text holds a secret is hidden as a text; other values stay as they are | answers: `the_export_answers_as_node` |
| exportTools: a number that JSON rounded is hidden when it equals a secret written as a decimal number | answers: `the_export_answers_as_node` |
| exportTools: a secret number of fewer than 8 characters hides no number by its value, only by its text | answers: `the_export_answers_as_node` |
| exportTools: a number that holds a secret where the schema needs a number is left out with its keyword | answers: `the_export_answers_as_node` |
| exportTools: at most MAX_EXPORTED tools a target, in the order the rules name them | `a_target_exports_at_most_200_tools_in_the_order_of_the_rules` |
| toolsFileText: the pid and start time, each tool with its target, and the budget of a session | `the_tools_file_holds_what_fits_the_budget_of_a_session`; `an_entry_that_keeps_its_list_is_counted_first_and_never_cut` |

## test/mcp-kind.test.js

Pure parts: the recorded answers. `open`, `perform`, `probe`, `close` and `sessionFiles`: `tests/kind.rs`, with the real client against the stand-ins where the JavaScript used a client of the test.

| Case | Covered by |
| --- | --- |
| validate: a local and a remote target, with their defaults | answers: `validate_answers_as_node`; `a_target_of_a_url_and_of_a_command_is_made_with_its_defaults` |
| validate: every inventory error | answers: `validate_answers_as_node`; `a_url_is_read_as_node_reads_it` |
| the names, the secrets, their hidden forms, the warnings and the agent notes of a target | answers: `what_a_local_target_needs_and_says_answers_as_node`, `the_notes_of_a_target_answer_as_node`, `the_lines_of_a_target_answer_as_node` |
| checkInput, auditedDetail and detailText: the call of ksproxy check, and what the audit keeps | answers: `the_notes_of_a_target_answer_as_node` |
| ruleWarnings: a url query name or a command word that seems to hold a secret, named by field and index, never the value | answers: `the_lines_of_a_target_answer_as_node`; `a_query_name_that_looks_like_a_secret_is_named_by_its_place` |
| a url with a secret in its path or its query: warnings by place, the record and the opening line without it, answers hide it | answers: `the_lines_of_a_target_answer_as_node`; `a_url_with_a_secret_in_its_path_or_query_is_connected_to_as_written_and_shown_without_it` |
| a plain env value of a local server that looks like a secret gets a warning by its name, never the value | answers: `the_lines_of_a_target_answer_as_node` |
| a local server hides the percent and form forms of a secret, and the token after a scheme word | answers: `what_a_local_target_needs_and_says_answers_as_node` |
| tailLines: secrets hidden again and each line clipped; the engine already dropped a cut secret from the whole text | answers: `the_notes_of_a_target_answer_as_node` |
| the kind meets the contract: no flag, the word mcp, and a tool that is never listed but answers | `the_kind_meets_the_contract_no_flag_the_word_mcp_and_a_tool_that_is_never_listed`; that `mcp_call` answers is of the part agent |
| open: the exact environment and the empty private folder of a local server; close removes the folder | `open_the_exact_environment_and_the_empty_private_folder_of_a_local_server` |
| open: a program that cannot be found or a private folder that cannot be made skips the target | `open_a_program_not_found_or_a_folder_not_made_skips_the_target`; an open that throws: the types leave none |
| open: a server that fails says why and its last stderr lines, every secret hidden | `open_a_server_that_fails_says_why_and_its_last_stderr_lines_hidden`; `what_a_failed_start_says_hides_every_secret_also_where_the_engine_did_not` |
| open: the limit covers the start and tools/list, and a stop ends the wait without saying more | `open_the_limit_covers_the_start_and_the_list_and_a_stop_says_no_more` |
| open: the notes name a rule the server does not match, and more than MAX_TOOLS tools | `open_the_notes_name_a_rule_the_server_does_not_match_and_too_many_tools` |
| perform: pinned arguments the tool declares are added, an undeclared argument is refused, then the call | `perform_pinned_arguments_are_added_an_undeclared_one_is_refused_then_the_call` |
| perform: the block list is checked again on the arguments that are really sent | `perform_the_block_list_is_checked_again_on_the_arguments_that_are_sent` |
| perform: a call is sent only when a rule allows the arguments that are sent | `perform_a_call_is_sent_only_when_a_rule_allows_the_arguments_that_are_sent` |
| open: a server whose pages of tools/list pass maxListBytes in all is skipped, over stdio and HTTP | `open_a_server_whose_pages_pass_the_limit_of_a_list_is_skipped_over_both` |
| the sample of ksproxy init names a reserved host, never a site that may be real | `the_kind_meets_the_contract_no_flag_the_word_mcp_and_a_tool_that_is_never_listed` |
| onEnd: a server that stops makes the target down and says its last lines, hidden; probe and downMessage follow | `a_server_that_stops_makes_the_target_down_and_says_its_last_lines` |
| sessionFiles: none without an open target; the budget of a session shortens the exported list and says so | `session_files_none_without_a_target_and_the_budget_of_a_session` |
| url targets: the connect gets the URL, the token header and the limits; calls, HTTP errors, pings and close | `url_targets_the_token_header_calls_pings_and_close`, `url_targets_basic_and_none_and_secret_headers`; the outcomes of a transport: `answer_of_answers_as_node` |
| url targets: the ping waits probeMs, or the pingTimeoutSeconds of the target, and the record shows only a set value | `url_targets_the_ping_waits_the_time_of_the_target_and_the_record_shows_only_a_set_value` |
| url targets: a secret that cannot go in a header, a failed connect and a failed list skip the target, hidden | `url_targets_a_secret_no_header_can_carry_or_a_failed_connect_skip_the_target`, `url_targets_a_list_that_fails_skips_the_target_and_ends_the_session` |
| the limits of a browser login and the fetch of the kind | `McpKind::limits.login`; `every_request_of_the_login_and_of_its_server_goes_through_the_fetch_of_the_kind` |
| answerOf: a 403 for a missing scope names the scopes the server asks for, else more scopes | answers: `answer_of_answers_as_node` |
| a 403 for a missing scope names the scopes only for an oauth login | a token login: `after_the_open_500_429_403_and_no_answer_keep_their_answers_and_nothing_is_refused`; a browser login: `a_403_insufficient_scope_names_the_scopes_and_the_target_stays_up` |
| a refused target: probe says down without a ping, downMessage gives the reason, a call is not sent | `the_call_that_meets_the_refusal_gets_the_fixed_text_and_later_calls_send_nothing`, `a_refused_target_says_down_sends_nothing_and_tells_the_core_once` |
| a 401 whose renewal gave true but whose resend could not make its header: the call was sent and refused | the engine: `a_401_whose_resend_cannot_make_its_header_keeps_the_first_401`; the kind: `a_401_on_the_call_sent_again_after_a_good_renewal_refuses_the_login_which_has_not_ended` |
| a call while another call refuses the target: only a 401 or a header never made gives the fixed text | `only_a_401_or_a_header_never_made_gives_the_fixed_text_once_another_call_refused` |

Also: `what_is_dropped_ends_the_server_and_removes_its_folder`, `with_v_each_request_is_a_line_and_without_it_none` and `a_ping_refuses_a_target_with_a_token_on_401_and_one_with_secret_headers_on_403` have no case in the JavaScript.

## test/mcp-refused.test.js

`tests/kind.rs`; `src/kind/tests.rs`.

| Case | Covered by |
| --- | --- |
| the closed list of reasons, the text for the agent, and refusedReason in the kind contract | `the_reasons_of_a_refused_target_are_a_closed_list` |
| the call that meets the refusal gets the fixed text: a token login | `the_call_that_meets_the_refusal_gets_the_fixed_text_and_later_calls_send_nothing` |
| the call that meets the refusal gets the fixed text: a basic login | `a_401_refuses_a_target_with_a_token_or_basic_login_only_and_the_core_is_told_once` |
| only a 401 after the open is a refusal: a 401 at the open is skipped | `a_401_at_the_open_is_skipped_and_nothing_is_told` |
| only a 401 after the open is a refusal: 500, 429, 403 and no answer keep their answers | `after_the_open_500_429_403_and_no_answer_keep_their_answers_and_nothing_is_refused` |
| a target without a login is never refused | `a_target_without_a_login_is_never_refused_its_ping_is_down` |
| the ping: a 401 refuses the target and gives down; then no request is sent | `after_a_ping_refused_the_target_no_request_is_sent_by_probe_perform_or_close` |
| close of a target that is not refused still ends its session with a DELETE | `url_targets_the_token_header_calls_pings_and_close` |
| a request on its way when another call meets the refusal is not sent again after it | `a_request_on_its_way_is_not_sent_again_after_a_refusal_and_keeps_its_answer` |
| an onRefused that throws does not change the answer | a Rust `Hook` returns nothing and cannot throw |
| an open without onRefused, as doctor gives it, keeps the refusal all the same | `a_401_refuses_a_target_with_a_token_or_basic_login_only_and_the_core_is_told_once`: the refusal is kept without the hook |

## test/mcp-client.test.js

`tests/stdio.rs`, against the stand-in server `examples/stand_in.rs`.

| Case | Covered by |
| --- | --- |
| modern: initialize is refused, server/discover finds the era, and every later request carries the protocol version | `modern_initialize_is_refused_and_server_discover_finds_the_era` |
| modern: each error a modern-only server gives to initialize leads to server/discover | `modern_each_error_to_initialize_leads_to_server_discover` |
| legacy: initialize gives the era, notifications/initialized follows, no request carries _meta and nothing unknown is sent | `legacy_initialize_gives_the_era_and_nothing_unknown_is_sent` |
| legacy: the era is the version the server answers, and serverInfo is cleaned and clipped | `legacy_the_era_is_the_answered_version_and_server_info_is_cleaned_and_clipped` |
| the start fails when initialize gets a line that is not JSON, gets no version, or neither era is accepted | `the_start_fails_for_a_line_that_is_not_json_no_version_or_no_era` |
| listTools reads every page and passes each cursor back | `list_tools_reads_every_page_and_passes_each_cursor_back` |
| listTools stops at MAX_TOOLS tools and says when the server had more | `list_tools_stops_at_max_tools_and_says_when_there_were_more` |
| listTools: an empty page or a cursor that is not a string ends the list; a page without a list or an error throws | `an_empty_page_or_a_cursor_that_is_no_string_ends_the_list` |
| a request from the server is answered: ping with an empty result, anything else as not supported, and the call goes on | `a_request_from_the_server_is_answered_and_the_call_goes_on` |
| inputRequired comes only from a 2026-07-28 result whose resultType is input_required | `input_required_comes_only_from_a_modern_result_of_that_type` |
| notifications, answers to nothing and JSON that is not a message are read and dropped | `notifications_and_what_is_no_message_are_read_and_dropped` |
| JSON-RPC errors are passed on with a number code and a text message, and an answer without a result is an error | `errors_are_passed_on_and_an_answer_without_a_result_is_one` |
| maxBytes cuts the text of a result at a character boundary, leaves every later part out and marks it truncated | `max_bytes_cuts_the_text_at_a_character_and_leaves_every_later_part_out` |
| a line over maxMessageBytes is skipped up to its newline: the call in flight ends as too large and is cancelled | `a_line_over_the_limit_is_skipped_and_the_call_in_flight_is_too_large` |
| an oversize line that no call is waiting for is dropped, and a tools/list page over the limit throws | `an_oversize_line_nobody_waits_for_is_dropped_and_a_list_over_the_limit_fails` |
| a line that is not JSON ends the call in flight as an error, and the next call works | `a_line_that_is_not_json_ends_the_call_and_the_next_one_works` |
| calls run one at a time, a ping does not wait for them, and a call whose limit passes in the queue is never sent | `calls_run_one_at_a_time_and_a_ping_does_not_wait` |
| at the time limit the call ends as timed out and notifications/cancelled names it | `at_the_time_limit_the_call_is_timed_out_and_cancelled` |
| the signal ends a call as timed out; a signal already aborted sends nothing | `a_stop_ends_a_call_as_timed_out_and_a_stop_already_there_sends_nothing` |
| a ping answered with an error still shows the server is there | `a_ping_answered_with_an_error_shows_the_server_is_there` |
| limitMs ends a slow start and stops the program, which was still running | `the_limit_ends_a_slow_start_and_stops_the_program` |
| the signal ends the wait at start; a signal already aborted starts nothing | `a_stop_ends_the_wait_at_start_and_one_already_there_starts_nothing` |
| a program that cannot be started gives a plain error | `a_program_that_cannot_be_started_gives_a_plain_error` |
| a server that exits during the start fails it with its exit code | `a_server_that_exits_during_the_start_fails_it_with_its_exit_code` |
| a server that exits during a call ends it; later calls, pings and lists see the end; onEnd is told | `a_server_that_exits_during_a_call_ends_it_and_all_that_follows_sees_the_end` |
| a server that exits between calls is seen by onEnd and by the next call; a callback that throws harms nothing | `a_server_that_exits_between_calls_is_seen_by_on_end_and_by_the_next_call` |
| a write right after the server exits, or to a server that closed its stdin, never throws | `a_write_to_a_server_that_exited_or_closed_its_stdin_never_fails_loud` |
| stderrTail gives the last lines of stderr without control characters, and nothing of stderr reaches an answer | `stderr_tail_gives_the_last_lines_without_controls_and_none_reaches_an_answer` |
| stderr is kept in a 64 KiB ring: only the newest lines stay | `stderr_is_kept_in_a_ring_of_64_kib` |
| stderrTail hides a secret that spans lines, and drops one that the 64 KiB ring or the end of stderr cut | `stderr_tail_hides_a_secret_over_lines_and_drops_one_that_was_cut` |
| close: a server that exits when stdin closes is not signalled | `close_a_server_that_exits_when_stdin_closes_is_not_signalled` |
| close: a server that stays after stdin closes gets SIGTERM after 2 seconds | `close_a_server_that_stays_gets_sigterm_after_2_seconds` |
| close: a server that ignores SIGTERM is killed 2 seconds later, with its process group; a call in flight ends | `close_a_server_that_ignores_sigterm_is_killed_with_its_group` |
| a program left in the group that keeps stdout open does not hold the end back | `a_program_left_in_the_group_that_keeps_stdout_open_does_not_hold_the_end_back` |
| the program gets exactly the environment and the working folder it was given | `the_program_gets_exactly_the_environment_and_the_folder_it_was_given` |
| listTools: each page counts as it was received, and the pages may take at most maxListBytes in all | `each_page_counts_as_received_and_all_pages_take_at_most_max_list_bytes` |
| a server that asks without reading its stdin cannot grow the backlog: answers wait for at most 1 MiB, calls still go | `a_server_that_asks_without_reading_cannot_grow_the_backlog` |
| a hidden text is hidden before the engine clips a server text: an error, serverInfo and the lines of stderr | `a_hidden_text_is_hidden_before_the_engine_clips_a_server_text` |

## test/mcp-activity.test.js

Over stdio: `tests/stdio.rs`; over HTTP: `tests/http_client.rs`. `activity_text` and `activity_of`: `src/activity/tests.rs`.

| Case | Covered by |
| --- | --- |
| stdio: initialize or discover, tools/list, a call and a ping, with no HTTP status | `activity_each_request_is_reported_with_no_http_status` |
| stdio: a call too large, not JSON, out of time or stopped by the end of the server | `activity_too_large_out_of_time_stopped_and_ended` |
| stdio: the start that is not ready in time reports a timeout, and a queued request that was never sent reports nothing | `activity_a_slow_start_is_a_timeout_and_a_request_never_sent_reports_nothing` |
| http, modern: discover, each page of tools/list, a call and a ping, with the status and the kind of the outcome | `reports_of_discover_each_page_a_call_and_a_health_check` |
| http, older era: initialize, the DELETE that ends the session, and a DELETE the server refuses | `reports_of_an_older_era_initialize_and_delete` |
| http: a session that expires is renewed and the request sent once more | `reports_of_a_renewed_session_and_a_resend` |
| http: a 401 that the login renews is sent once more, as a resend | `reports_of_a_401_that_the_login_renews` |
| http: an HTTP error, a JSON-RPC error, an answer cut off, not JSON or too large | `reports_of_an_http_error_a_json_rpc_error_cut_off_not_json_and_too_large` |
| http: a request that got no response gives the fixed reason when there is one, else none | `reports_of_a_request_that_got_no_response` (the reason); a failure without one waits for no test: `Report` takes the reason as the fetch gives it |
| http: the wait ends at its limit or at a stop | `reports_of_a_wait_that_ends_at_its_limit_or_at_a_stop` |
| http: the DELETE that is not answered in time is a timeout; a request that is not made reports nothing | `reports_of_a_delete_out_of_time_and_none_for_what_is_not_sent` |
| a callback that throws changes nothing, and without one nothing is built | `without_a_callback_nothing_is_built_and_requests_go_the_same`; a Rust callback returns nothing and cannot throw |
| http: a wait that ends while the login renews reports no resend, and a close ends the request in flight as none | `reports_of_a_wait_that_ends_while_the_login_renews_and_of_a_close` |

Also: `a_dropped_call_is_cancelled_and_gives_up_its_place`, `a_dropped_start_and_a_dropped_client_end_the_program` and `hostile_lines_change_nothing_about_the_answer_of_a_call` have no case in the JavaScript, nor has `the_time_of_a_report_starts_when_the_request_goes_out_not_when_its_headers_are_asked`.

## test/mcp-http.test.js

`tests/http_client.rs`, with `fetch` of Node (`ksp_base::http::NodeFetch`), against the stand-in of `tests/common/mcp.rs`.

| Case | Covered by |
| --- | --- |
| modern, JSON: server/discover finds the era, and every request carries the token, the version and Mcp-Method | `modern_json_finds_the_era_and_every_request_carries_the_token_the_version_and_mcp_method` |
| modern, SSE: lines to drop, every page, and the stream ends at the answer | `modern_sse_reads_among_lines_to_drop_every_page_and_ends_at_the_answer` |
| legacy: each answer a session server gives to server/discover leads to initialize | `legacy_each_answer_of_a_session_server_to_discover_leads_to_initialize` |
| legacy: the session id and the version go on every later message, and DELETE ends the session | `legacy_the_session_id_and_version_go_on_every_later_message_and_delete_ends_the_session` |
| a request from the server inside a stream is answered by POST | `a_request_from_the_server_inside_a_stream_is_answered_by_post` |
| a session that expires is renewed once and the request repeated once | `a_session_that_expires_is_renewed_once_and_the_request_repeated_once` |
| one re-initialize at a time; a late 404 only repeats | `one_reinitialize_at_a_time_and_a_late_404_only_repeats` |
| a renewal that fails leaves the 404 as the answer, and the next request renews again | `a_renewal_that_fails_leaves_the_404_and_the_next_request_renews_again` |
| modern: Mcp-Name and an Mcp-Param header for each argument marked x-mcp-header | `modern_mcp_name_and_an_mcp_param_header_for_each_marked_argument` |
| modern: a value that cannot be sent in a header fails closed, and nothing is sent | `modern_a_value_that_no_header_can_carry_fails_closed_and_nothing_is_sent` |
| a redirect is never followed | `a_redirect_is_never_followed` |
| an HTTP error gives the status and Retry-After in seconds, never its body | `an_http_error_gives_the_status_and_retry_after_in_seconds_never_its_body` |
| an answer that ends without the answer | `an_answer_that_ends_without_the_answer_is_cut_off` |
| an answer that is not JSON | `an_answer_that_is_not_json` |
| maxMessageBytes caps a JSON body, an SSE line and the data of one event | `the_limit_of_a_message_caps_a_body_a_line_and_the_data_of_one_event` |
| a hostile stream never holds a call or grows | `a_hostile_stream_never_holds_a_call_or_grows` |
| at the time limit a modern stream is closed; an older call is also cancelled | `at_the_time_limit_a_modern_stream_is_closed_and_an_older_call_cancelled` |
| calls run at the same time, and each answer is taken only from its own request | `calls_run_at_the_same_time_and_each_takes_only_the_answer_with_its_id` |
| the token from headers() goes on every request, ksproxy's own headers win, and no error text holds it | `the_token_goes_on_every_request_ksproxys_headers_win_and_no_error_text_holds_it` |
| ping: up, refused, forbidden or down | `health_up_for_an_answer_or_429_refused_forbidden_or_down` |
| the start: limitMs, the signal, a server out of reach, and failures of initialize | `the_start_its_limit_its_stop_a_server_out_of_reach_and_failures_of_initialize` |
| close: a call in flight ends, onEnd is told, later requests see the end, and DELETE has a limit | `close_ends_a_call_in_flight_tells_on_end_and_delete_has_a_limit` |
| SSE reading: CRLF, data without a space, data over several lines, comments and other fields | `sse_reading_crlf_data_without_a_space_over_several_lines_comments_and_other_fields` |
| SSE reading: what follows the answer in the same chunk is not read | `sse_reading_what_follows_the_answer_is_not_read` |
| listTools over HTTP: the pages may take at most maxListBytes in all | `list_tools_over_http_the_pages_take_at_most_the_limit_of_a_list` |
| a hidden text is hidden before the engine clips a server text over HTTP | `a_hidden_text_is_hidden_before_a_server_text_is_clipped` |
| a token that holds a space is hidden whole in a server error | `a_token_that_holds_a_space_is_hidden_whole_in_a_server_error` |
| headers may be async | the futures of `Headers`: every case of the file |
| a request whose headers() throws is marked notSent; a fetch that fails after the header is not | `a_request_whose_headers_fail_is_not_sent_and_reaches_no_server` |
| a 401 whose resend cannot make its header keeps the first 401 | `a_401_whose_resend_cannot_make_its_header_keeps_the_first_401` |
| onUnauthorized: called once on a 401; true sends the request once more | `on_unauthorized_is_told_the_header_sent_and_true_sends_the_request_once_more` |
| onUnauthorized that gives false, or rejects: the 401 stands | `on_unauthorized_that_gives_false_or_fails_leaves_the_401_and_nothing_is_sent_again` |
| a 403 carries its challenge and calls no onUnauthorized; a refused connect names its HTTP status | `a_403_carries_its_challenge_and_calls_no_on_unauthorized_and_a_refused_connect_names_its_status` |
| a caller without onUnauthorized: a 401 is given at once | `a_caller_without_on_unauthorized_gets_a_401_at_once_sent_once` |
| health, 2026-07-28: server/discover in place of ping | `health_of_2026_07_28_sends_server_discover_in_place_of_ping` |
| health, older era: ping, with the session renewed on a 404 | `health_of_an_older_era_pings_and_renews_the_session_on_a_404` |
| a server out of reach gives a reason from a fixed list, chosen by the code of the error only | through `fetch` of Node: `a_server_out_of_reach_gives_a_reason_from_the_fixed_list` (a closed port, a name not found, a connection closed or reset); the certificate reasons and the codes of the list: the tests of `ksp_base::http` |
| the 2026-07-28 stand-in: ping and others are 404, and no session id | a test of the JavaScript fixture |

Also: `a_client_that_is_dropped_ends_its_requests`, `a_half_surrogate_in_an_answer_is_read_as_the_replacement_character` and `an_http_date_is_read_as_node_reads_it` (in `src/client/tests.rs`) have no case in the JavaScript.

## test/oauth-discover.test.js

The requests and discovery: `tests/discover.rs`, against the stand-ins of `tests/common/`. `tests/oauth.rs`: random texts decided by Node (`tests/random/oauth.mjs`).

| Case | Covered by |
| --- | --- |
| holdsHidden: a text of 8 characters or more anywhere; a shorter one only as a whole query value, path part or word | answers: `the_texts_of_a_login_answer_as_node`; random |
| holdsHidden: a short text with a separator anywhere, a host label in any case, as written and decoded, and the port | answers: `the_texts_of_a_login_answer_as_node`; `the_port_and_the_host_are_read_as_they_are_written`; random |
| parseChallenge reads a Bearer challenge | answers: `the_texts_of_a_login_answer_as_node`; random |
| parseChallenge reads the header as a list of challenges and takes the first Bearer one | answers: `the_texts_of_a_login_answer_as_node`; random |
| parseChallenge stays fast on a header of 200,000 characters | `parse_challenge_stays_fast_on_a_long_header` |
| the limits of a request of the login | `LOGIN_REQUEST`, `MAX_LOGIN_ANSWER_BYTES`: the constants; `an_answer_that_is_too_large_or_no_object_and_a_server_out_of_reach_give_their_text`, `the_time_limit_ends_a_server_that_sends_nothing_stops_or_trickles` |
| discover follows the pointer of the 401, reads the metadata of the issuer and gives its four addresses | `discover_follows_the_pointer_and_reads_the_metadata_of_the_issuer` |
| without a pointer, the two well-known places of the resource are tried in order | `without_a_pointer_the_two_well_known_places_are_tried_in_order` |
| a server that asks for no login names no resource metadata | `a_server_that_asks_for_no_login_names_no_resource_metadata` |
| a pointer to another origin, or to an address that is not http or holds a user name, is not followed | `a_pointer_to_another_origin_or_to_no_clean_address_is_not_followed` |
| the resource and the issuer must match exactly | `the_resource_and_the_issuer_must_match_exactly` |
| a root address matches its resource with or without the last /, and the resource is given as the metadata wrote it | `a_root_address_matches_its_resource_with_or_without_the_last_slash` |
| any other way of writing the same address is another address | `any_other_way_of_writing_the_same_address_is_another_address` |
| an address with a space, a control character or a character outside ASCII is refused, wherever a server gives it | `an_address_that_is_not_clean_is_refused_wherever_a_server_gives_it`; random |
| the metadata of an issuer with a path, and without one, is asked at the places of the rules, in order | `the_metadata_of_an_issuer_is_asked_at_the_places_of_the_rules_in_order` |
| no request of the login follows a redirect | `no_request_of_the_login_follows_a_redirect` |
| plain http is found, not refused | `plain_http_is_found_and_an_address_is_checked_before_it_is_asked`; answers: `the_texts_of_a_login_answer_as_node` |
| a registration and a revocation address may be left out; the two others may not | `a_registration_and_a_revocation_address_may_be_left_out` |
| an address of the metadata is at most 2,048 characters long, required or optional | `an_address_of_the_metadata_is_at_most_2048_characters_long` |
| the list of authorization servers must be a list of texts that is not empty; the first is the issuer | `the_authorization_servers_are_a_list_of_texts_and_the_first_is_the_issuer` |
| the scopes: from the 401, from the two documents, and issInAnswer | `the_scopes_come_from_the_401_and_from_the_two_documents` |
| scopesFor: the target first, then the 401, then the metadata, then none; offline_access once when the issuer lists it | `scopes_for_the_target_first_then_the_401_then_the_metadata`; answers: `scopes_for_answers_as_node`; `a_scope_name_is_printable_ascii_without_space_quote_and_backslash` |
| an answer that is too large, one that is not a JSON object, and a server out of reach each give their text | `an_answer_that_is_too_large_or_no_object_and_a_server_out_of_reach_give_their_text` |
| askJson sends a form or JSON, never follows, stops with the signal, and gives the headers | `ask_json_sends_a_form_or_json_stops_and_gives_the_headers` |
| the time limit of a request ends a server that sends nothing, stops after the head, or sends a byte now and then | `the_time_limit_ends_a_server_that_sends_nothing_stops_or_trickles` |
| loopbackFetch never follows a redirect past its guard | a test of the JavaScript fixture, not of ksproxy: the Rust test fetch follows no redirect (`tests/common/http.rs`) |
| the stand-in of the authorization server: register, authorize, the code, the renewals, the refusals and the revocation | a test of the JavaScript fixture; the Rust stand-in (`tests/common/auth.rs`) is used by the tests of the login |
| the stand-in of the authorization server: an unknown client, an error, no iss, a refused registration and a change of the answer | a test of the JavaScript fixture |
| the OAuth mode of the MCP stand-in: a token that accept takes goes through; others get 401 or 403 | a test of the JavaScript fixture |

## test/oauth-client.test.js

`tests/oauth_client.rs`; the broken files there are read as Node reads them.

| Case | Covered by |
| --- | --- |
| the first call registers once and remembers the client id | `the_first_call_registers_once_and_remembers_the_client_id` |
| the state folder gets mode 0700 whatever it was | `the_state_folder_gets_mode_0700_whatever_it_was` |
| registrations at the same time do not overwrite each other | `registrations_at_the_same_time_do_not_overwrite_each_other` |
| two logins for the same pair at once leave the pair once | `two_logins_for_the_same_pair_at_once_leave_the_pair_once` |
| an entry that is not well formed is not written, and the other entries stay | `an_entry_that_is_not_well_formed_is_not_written` |
| a second call with the same issuer and redirect address registers nothing | `a_second_call_registers_nothing_another_port_or_issuer_does` |
| another port or another issuer registers again | `a_second_call_registers_nothing_another_port_or_issuer_does` |
| a client secret is never kept, returned or sent | `a_client_secret_is_never_kept_returned_or_sent` |
| no registration address, a refusal and an unusable answer give the fixed texts | `no_registration_address_or_a_refusal_gives_the_fixed_texts` |
| an answer without a usable client_id is refused, and nothing is remembered | `an_answer_without_a_usable_client_id_is_refused_and_nothing_is_remembered` |
| an answer that is not JSON is refused as unusable | `an_answer_without_a_usable_client_id_is_refused_and_nothing_is_remembered` |
| a registration address that cannot be reached gives the error of the request | `a_registration_address_out_of_reach_gives_the_error_of_the_request` |
| the stop signal reaches the request | `the_stop_reaches_the_request` |
| a clients.json that cannot be used counts as empty and is written again whole | `a_file_that_cannot_be_used_counts_as_empty_and_is_written_again_whole` |
| a clients.json that cannot be read counts as empty | `a_file_that_cannot_be_read_counts_as_empty` |
| an entry of the file is found, and a write that fails still gives the client id | `an_entry_of_the_file_is_found_and_a_write_that_fails_still_gives_the_id` |
| after 101 registrations the file holds the newest 100 | `after_101_registrations_the_file_holds_the_newest_100` |
| the constants | `after_101_registrations_the_file_holds_the_newest_100` |
| a client id that holds a hidden text is not used | `a_client_id_that_holds_a_hidden_text_is_not_used` |

## test/browser-login.test.js

`tests/browser_login.rs`. `tests/browser_random.rs`: random pasted addresses, request lines, token answers and authorization addresses, read by Node (`tests/random/browser.mjs`).

| Case | Covered by |
| --- | --- |
| challengeOf is the S256 of RFC 7636, and pkcePair and newState are new random texts | `challenge_is_s256_and_the_pair_and_the_state_are_new_random_texts`; answers: `the_pure_functions_answer_as_node` |
| PKCE with S256 and the exact redirect address | `pkce_with_s256_and_the_exact_redirect_address` |
| the scope is left out when there is none, and the resource is the one discover gave | `the_scope_is_left_out_when_there_is_none_and_the_resource_is_as_written` |
| the listener is on 127.0.0.1 only, on a free port or on callbackPort; a taken port is said | `the_listener_is_on_127_0_0_1_only_on_a_free_port_or_the_one_given` |
| the answer of the browser is checked: a wrong state, path or method gets 400 | `a_wrong_state_path_or_method_gets_400_and_the_wait_goes_on`; random |
| the answer of the browser is checked: error, iss | `an_error_or_another_issuer_in_the_answer_ends_the_login`; random |
| the paste: the address the browser ended on gives the code; any other address is said and asked again | `the_pasted_address_gives_the_code_and_any_other_is_said_and_asked_again`; random |
| a question that fails leaves the callback, and a terminal that cannot ask opens nothing | `a_question_that_ends_leaves_the_callback_and_a_terminal_that_cannot_ask_opens_nothing`; a Rust question cannot fail, it ends as cancelled; an opener returns nothing and cannot throw |
| a callback that comes before wait is kept, and one after the answer gets 400 | `a_callback_that_comes_before_wait_is_held_and_one_after_the_answer_gets_400` |
| Ctrl-C at the paste question emits SIGINT once; the stop signal then ends the login | the question ended once and not asked again: `a_question_that_ends_leaves_the_callback_and_a_terminal_that_cannot_ask_opens_nothing`; SIGINT and raw mode are of the terminal (part secrets) |
| the wait: the time limit and the stop signal end it, close the listener and end the question | `the_time_limit_and_the_stop_end_the_wait_close_the_listener_and_end_the_question` |
| a stop during the registration or the trade ends the login with the stopped text | `a_stop_during_the_registration_or_the_trade_gives_the_stopped_text` |
| the client id: a refused registration ends the login and closes the listener | `a_refused_registration_ends_the_login_before_anything_is_shown` |
| the token answer: refused, unreachable, or one that cannot be used | `a_token_answer_that_is_refused_redirects_or_cannot_be_used` |
| without an opener nothing is opened, and the login still ends through the callback or the paste | `without_an_opener_the_login_ends_through_the_callback_or_the_paste` |
| showAddress gets the address in place of the opener | `show_address_gets_the_address_in_place_of_the_opener` |
| showAddress that cannot give the address ends the login at once, and frees the port | `show_address_that_cannot_give_the_address_ends_the_login_and_frees_the_port` |
| close ends a connection that sent half a request head | `close_ends_a_connection_that_sent_half_a_request` |
| readTokens: what a token answer must hold | `what_a_token_answer_must_hold`; random |
| authorizeAddress: every parameter through searchParams, and the href of the address of the server | answers: `the_pure_functions_answer_as_node`; random |
| the address shown and opened is the href of the server address, given whole and without a shell | `the_address_shown_and_opened_is_the_href_of_the_server_address`; no shell: `open_browser_runs_open_on_macos_and_xdg_open_on_a_linux_desktop_else_nothing` |
| openBrowser: open on macOS, xdg-open on a Linux desktop, else nothing | `open_browser_runs_open_on_macos_and_xdg_open_on_a_linux_desktop_else_nothing` |
| hidden: every note hides it, also the address shown, and a token that holds it is not used | `every_note_hides_the_hidden_texts_also_the_address_shown`, `what_a_token_answer_must_hold` |
| readTokens: an access or a refresh token that holds a hidden text cannot be used | `what_a_token_answer_must_hold` |

Also: `a_login_that_is_dropped_frees_its_port_and_its_turn` has no case in the JavaScript.

## test/mcp-login.test.js

`tests/login.rs`, with a stand-in of the store in memory.

| Case | Covered by |
| --- | --- |
| the fixed texts, the limits and the name of a login | `the_fixed_texts_the_limits_and_the_name_of_a_login`; answers: `the_name_and_the_plain_warning_answer_as_node` |
| first start: the browser login runs, and nothing is written until remember | `first_start_the_browser_login_runs_and_nothing_is_written_until_remember` |
| plain http is said once, naming each address of the login that has it, and never its host | `plain_http_is_said_once_before_any_other_line_and_never_its_host` |
| plainLoginWarning: one line naming the plain http addresses | answers: `the_name_and_the_plain_warning_answer_as_node` |
| no remembered login and no browser, or a terminal that cannot ask: not logged in | `no_remembered_login_and_no_browser_or_no_terminal_is_not_logged_in` |
| a reconnect gives showAddress | `a_reconnect_gives_show_address_and_the_login_runs_without_a_terminal_that_can_ask` |
| later start: a login that ends in 10 minutes is used; one that ends in 30 seconds is renewed first | `a_login_that_ends_later_is_used_and_one_that_ends_soon_is_renewed_first` |
| a login is never sent to another server | `a_login_is_never_sent_to_another_server` |
| the scopes of a remembered login | `the_scopes_of_a_remembered_login_hold_every_name_of_the_target` |
| a remembered value that is not a login of this shape is not used | `a_remembered_value_that_is_no_login_of_this_shape_is_not_used` |
| the new long token is written before the new short one is used | `the_new_long_token_is_written_before_the_new_short_one_is_given`, `the_new_short_token_is_given_only_after_its_write` |
| renewals never overlap, also between two processes | `renewals_never_overlap_also_between_two_processes` |
| a lock of a pid that is gone, or older than lockStaleMs, is taken over | `a_lock_of_a_gone_pid_or_an_old_one_is_taken_over_and_one_held_too_long_keeps_the_login` |
| withLoginLock: the lock file, its release, a stop, and a lock that cannot be made | `the_lock_file_its_release_a_stop_and_a_lock_that_cannot_be_made`; work that throws: `work_under_a_lock_that_is_dropped_releases_it` |
| renew of a header that is no longer the current one | `a_header_that_is_no_longer_the_current_one_sends_nothing_and_gives_true` |
| a refused renewal ends the login | `a_refused_renewal_ends_the_login_once_and_nothing_more_is_sent`; a Rust `Hook` cannot throw |
| each refusal of the token address ends the login | `each_refusal_of_the_token_address_ends_the_login_and_any_other_failure_keeps_it` |
| at open, a refused renewal of a remembered login is a login that is not there | `at_open_a_refused_renewal_of_a_remembered_login_is_a_login_that_is_not_there` |
| a damaged item is a login that is not there; an error of the store skips the target | `a_damaged_item_is_no_login_and_an_error_of_the_store_skips_the_target` |
| the writes of a renewal | `the_writes_of_a_renewal_none_before_remember_and_a_failed_one_is_said` |
| a renewal whose store fails gives false and keeps the login | `a_renewal_whose_store_fails_gives_false_and_keeps_the_login` |
| under the lock, a damaged item or one of a wrong shape is renewed and replaced | `under_the_lock_a_damaged_or_wrong_item_is_renewed_with_the_own_token_and_replaced` |
| under the lock, an item that is gone or is another login is not written over | `under_the_lock_an_item_gone_or_of_another_login_is_not_written_over` |
| after a failed write the login keeps its own long token | `after_a_failed_write_the_login_keeps_its_own_long_token` |
| remember waits for a renewal under way | `remember_waits_for_a_renewal_under_way_and_a_renewal_waits_for_remember`, `a_renewal_asked_during_a_slow_remember_waits_for_it` |
| the new short token is used only after its write | `the_new_short_token_is_given_only_after_its_write` |
| a remembered login about to end without a refresh token | `a_remembered_login_about_to_end_without_a_long_token_is_no_login` |
| a short-lived token is renewed at half of its lifetime | `a_short_lived_token_is_renewed_at_half_of_its_lifetime_and_a_long_one_near_its_end` |
| a stale lock that changes between its two reads is not removed | `a_stale_lock_that_changed_since_it_was_seen_is_not_removed` (src/login/lock.rs) |
| a lock that is gone by the time it is read is waited for | a lock that cannot be read is waited for: the folder and the link in `the_lock_file_its_release_a_stop_and_a_lock_that_cannot_be_made`; no hook puts a removal between the make and the read |
| withLoginLock gives fn held | `the_lock_file_its_release_a_stop_and_a_lock_that_cannot_be_made` |
| a renewal whose lock is replaced before the token request sends nothing | `held_is_asked_before_the_long_token_is_sent` |
| a named pipe at the place of the lock is waited for | `a_named_pipe_at_the_place_of_the_lock_is_waited_for_and_does_not_hang` |
| a read error at the release gives the result of fn back | a lock that cannot be read at the release stays (`Guard`); a test cannot make a regular file fail to read |
| held is asked before the long token of an item of another process is sent | `held_is_asked_before_the_long_token_is_sent` |
| held is asked before the renewal that replaces a damaged or wrong-shaped item | `held_is_asked_before_the_long_token_is_sent` |
| held is asked before the renewal of a login whose item is gone or is another login | `held_is_asked_before_the_long_token_is_sent` |
| storedAccess follows a good write of a renewal, remember and a take | `after_a_failed_write_the_login_keeps_its_own_long_token`, `a_good_write_then_a_failed_one_never_sends_the_login_back` |
| the early renewal of a token got by this login is at most renewBeforeMs before its end | `a_short_lived_token_is_renewed_at_half_of_its_lifetime_and_a_long_one_near_its_end` |
| a remembered client id must follow the rule of a client id | `a_remembered_value_that_is_no_login_of_this_shape_is_not_used` |
| the item read again under the lock | `the_item_read_again_under_the_lock_is_taken_when_newer_and_good` |
| a token answer without a refresh token keeps the old one | `a_token_answer_without_a_long_token_keeps_the_old_one` |
| hidden holds every token the login held | `hidden_holds_every_token_the_login_held_as_it_is_and_in_its_json_forms` |
| no renewal after a stop | `no_renewal_after_a_stop_or_once_the_entry_is_closed` |
| no renewal once the entry of the login is closed | `no_renewal_after_a_stop_or_once_the_entry_is_closed` |
| the reasons of a failed login are wrapped | `the_reasons_of_a_failed_login_are_wrapped_and_the_stopped_text_passes_through` |
| the limits of the kind are the default | `the_fixed_texts_the_limits_and_the_name_of_a_login` |
| with vaultAccess: no file of the store holds a token, and a damaged login is said | of the part secrets (the store); here the stand-in store |
| a lock that cannot be opened for its read is waited for | `the_lock_file_its_release_a_stop_and_a_lock_that_cannot_be_made` (a link to itself) |
| renewalError: null until a renewal fails | `renewal_error_is_the_reason_of_the_last_failure_and_none_after_one_that_works` |
| renewalError after the lock was not free, was replaced, the store failed, or a throw | `a_lock_of_a_gone_pid_or_an_old_one_is_taken_over_and_one_held_too_long_keeps_the_login`, `held_is_asked_before_the_long_token_is_sent`, `a_renewal_whose_store_fails_gives_false_and_keeps_the_login` |
| renewalError is left as it was by a refusal | `a_refusal_leaves_the_renewal_error_as_it_was` |
| withLoginLock tells a lock whose folder is gone from one that cannot be made | `the_lock_file_its_release_a_stop_and_a_lock_that_cannot_be_made` |
| the folder of the store removed while the login is open | `the_folder_of_the_store_gone_the_login_is_renewed_in_memory_with_its_own_token` |
| a closed renewal whose item still holds the long token it sent writes the renewed tokens | `a_closed_renewal_writes_the_new_tokens_over_the_long_token_it_sent_and_takes_none` |
| a closed renewal writes nothing when the item holds other tokens, is gone, is damaged, cannot be read | `a_closed_renewal_writes_nothing_over_other_tokens_or_without_new_ones` |
| a closed renewal writes nothing when the answer gives no new tokens | `a_closed_renewal_writes_nothing_over_other_tokens_or_without_new_ones` |
| a closed renewal of a login that is not remembered reads and writes nothing | `a_closed_renewal_of_a_login_that_is_not_remembered_reads_and_writes_nothing` |
| a closed renewal whose answer gives no new long token | `a_closed_renewal_writes_the_new_tokens_over_the_long_token_it_sent_and_takes_none` |
| a closed renewal compares the long token | the same two tests |

Also: `a_renewal_that_its_caller_gives_up_still_ends_and_writes` has no case in the JavaScript.

## test/mcp-oauth-start.test.js

`tests/kind_oauth.rs`: the kind with the stand-ins of an authorization server and of an MCP server; what `start` and `doctor` print and write is the core's.

| Case | Covered by |
| --- | --- |
| the first start logs in through the browser and remembers the login; a second start only uses it | `the_first_open_logs_in_through_the_browser_and_remembers_it_and_a_second_one_only_uses_it` |
| start -v: the requests of an oauth target are lines, and none holds a token or the address | `the_lines_of_the_requests_of_start_v_hold_no_token_and_not_the_address` |
| while the table runs, a line of the login that the owner acts on is never cut | the core's table |
| --log-format without {command}: the lines of the login come in the default format | the core's |
| without a terminal a target that needs a login is skipped, nothing opened or registered | `without_a_terminal_there_is_no_browser_login` |
| the opener gets the address and the environment of a credential command | the core's: `LoginCtx.open_browser` is its hook; `open_browser` alone: `tests/browser_login.rs` |
| the opener gets no credential variable of another project or inventory file | the core's, as above |
| every request of the login and of its server goes through the fetch of the kind | `every_request_of_the_login_and_of_its_server_goes_through_the_fetch_of_the_kind` |
| the question for the pasted address starts with the label of the terminal | `tests/browser_login.rs`: the question and its label; the kind passes `LoginCtx.label` on |
| a stop while the login waits for the browser ends the start | `a_stop_while_the_login_waits_for_the_browser_ends_the_open_and_nothing_is_remembered`; the port: `the_time_limit_and_the_stop_end_the_wait_close_the_listener_and_end_the_question` |
| a login that cannot be remembered is said, and the target is up | `a_line_hides_the_texts_of_the_login_a_store_that_names_the_old_token_gets_hidden` (a renewed one); `the_writes_of_a_renewal_none_before_remember_and_a_failed_one_is_said` |
| while open: a call renews first when due, a 401 renews once, a refused renewal ends the login | `a_call_renews_first_when_due_a_401_renews_once_and_a_refused_renewal_ends_the_login` |
| a renewal refused at a header: the request is not sent, the next call is refused at once | `a_renewal_refused_at_a_header_ends_the_login_and_the_request_is_not_sent` |
| 403 insufficient_scope names the scopes, and the target stays up | `a_403_insufficient_scope_names_the_scopes_and_the_target_stays_up` |
| a renewed token is hidden in what the agent sees | `an_error_of_the_server_that_names_the_credential_is_hidden`, `a_token_renewed_for_a_call_is_hidden_in_the_result_of_that_call_in_every_form`; a result is hidden by the core with `hidden_now` |
| a token renewed for a call is hidden in its result in every form, never in the log | `a_token_renewed_for_a_call_is_hidden_in_the_result_of_that_call_in_every_form`; the log is the core's |
| no part of a login is shown or written in the clear | the lines: `the_lines_of_the_requests_of_start_v_hold_no_token_and_not_the_address`, `tests/login.rs`, `tests/browser_login.rs`; the files of a session are the core's |
| two targets with the same url are two logins, and a changed url makes a new login | `tests/login.rs`: the name of a login, and a remembered value of another url |
| startMany: one login at a time, each named PROJECT/TARGET | the core's; the name: `the_name_and_the_plain_warning_answer_as_node` |
| doctor: a remembered login is OK, a due one is renewed, none is a FAIL | the core's (`browser: false`): `no_remembered_login_and_no_browser_or_no_terminal_is_not_logged_in` |
| a remembered login the server refuses at the connect leads to a new login, or to not logged in | `a_remembered_login_that_the_server_refuses_leads_to_a_new_one_and_the_old_texts_stay_hidden`, `a_renewal_that_works_but_whose_token_the_server_refuses_leads_to_a_new_login_too` |
| a server that names an old token as a host is not named | `a_line_never_holds_a_text_of_the_login_a_server_that_names_an_old_token_as_a_host_is_not_named` |
| a store whose write names the old token gets [hidden] | `a_line_hides_the_texts_of_the_login_a_store_that_names_the_old_token_gets_hidden` |
| a server out of reach, a refused connect, a failed list and a second refusal skip the target | `a_server_out_of_reach_a_refused_connect_and_a_second_refusal_skip_the_target`, `a_list_of_tools_that_fails_skips_the_target_and_the_login_is_not_remembered` |
| a renewal that fails without a refusal skips the target with its reason, no browser | `a_renewal_that_fails_without_a_refusal_skips_the_target_with_its_reason_no_browser_the_login_kept` |
| a token address out of reach at start: the reason says so | the reason: `tests/login.rs`; the kind gives it as the case above |
| doctor: a renewal that fails without a refusal is a FAIL | the core's |
| a renewal that works and a 401 that stays: without a terminal, not logged in | `a_renewal_that_works_and_a_401_that_stays_without_a_terminal_is_not_logged_in` |
| a 401 after a failed renewal while the start is stopped says the stop | `a_401_after_a_failed_renewal_while_the_start_is_stopped_says_the_stop`, `any_other_failure_of_the_connect_keeps_its_own_text_also_after_a_failed_renewal`. No test reaches the check of the stop in this branch: the engine gives the stop before the 401 |
| a lock of another live process at start: skipped with the reason of the renewal | `a_lock_of_another_live_process_runs_the_connect_out_of_time_and_the_reason_is_the_renewal` |
| a renewal that failed, then a refused one: a new login, or not logged in | `at_open_a_refused_renewal_of_a_remembered_login_is_a_login_that_is_not_there`; the kind: the case of a remembered login refused at the connect |
| a refused renewal while open refuses the login: onRefused once, nothing sent after | `a_call_renews_first_when_due_a_401_renews_once_and_a_refused_renewal_ends_the_login` |
| a 401 on the call sent again after a good renewal refuses the login | `a_401_on_the_call_sent_again_after_a_good_renewal_refuses_the_login_which_has_not_ended` |
| requests on their way at a refusal: no header after it, no renewal on a late 401 | `a_late_401_of_a_call_on_its_way_when_the_login_is_refused_sends_and_renews_nothing_more`, `a_401_that_comes_once_the_target_is_refused_renews_nothing`, `what_a_request_sends_after_the_refusal_renews_nothing_not_even_the_notice_of_a_stop` |
| a renewal that fails without a refusal refuses nothing | `a_renewal_that_fails_refuses_nothing_the_401_keeps_its_answer_and_a_later_call_works` |
| a stop refuses nothing | `a_stop_refuses_nothing_a_401_after_it_and_a_401_whose_renewal_it_ended` |
| a ping answered 401 after a good renewal refuses the login | `a_ping_answered_401_after_a_good_renewal_refuses_the_login` |
| the end of a first login that the open replaced refuses nothing | `a_renewal_that_works_but_whose_token_the_server_refuses_leads_to_a_new_login_too` |
| a refused login is not renewed at close, not even for the DELETE | `a_refused_login_is_not_renewed_at_close_a_due_token_sends_nothing_not_even_the_delete`; a good one: `a_legacy_server_gets_the_delete_of_a_login_that_is_good`, `the_delete_of_a_closed_target_does_not_renew_a_due_token` |
| start: a refused login gives one DOWN line, a down record, later calls refused | the core's; the kind: `refused_reason` and `down_message` above |
| start: after a refused login nothing is renewed, asked, opened or read | the core's; the kind sends nothing: the refused cases above |
| a secret header that cannot be sent skips an oauth target first | `a_secret_header_that_cannot_be_sent_skips_the_target_before_anything_is_asked` |
| the target's headers go with each request, and no text of a secret header is used as a token | `the_headers_of_the_target_go_with_each_request_under_the_header_of_the_login`, `a_token_of_a_server_that_holds_a_secret_header_is_not_used`, `the_secret_headers_of_a_browser_login_are_hidden_as_they_are_trimmed_echoed_and_in_json` |

## Recorded calls where Node's 100 ms ran out

`the_matching_of_rules_answers_as_node` (function `as_node_gives_up`). Node gives up on the slow pattern and counts it as matching, so the call is blocked. The engine of Rust finishes within its 400 ms and finds that the pattern does not match, so `blocked_call` gives no refusal: the allow list then decides (rust/DIFFERENCES.md, `regex(...)` rules). On a machine too slow for that, Rust answers as Node, with "400 ms" in the text. S is `.*.*.*.*.*.*.*.*.*.*.*.*`, `a*N` is N letters `a`.

| Block rule `block[0]` | Call | Node | Rust |
| --- | --- | --- | --- |
| `get {"q":"regex(get Sx)"}` | `get {"q":"get " + a*995}` | blocked: took longer than 100 ms on the argument q | not blocked |
| `x {"k":"regex(Sx)"}` | `x {"k":a*995}` | blocked: took longer than 100 ms on the argument k | not blocked |
| `x {"k":"regex(Sxy?y?...y?)"}` (30 times `y?`) | `x {"k":a*995}` | blocked: took longer than 100 ms on the argument k | not blocked |
| `x {"k":"regex(b)","m":"regex(Sx)"}` | `x {"k":a*1001,"m":a*995}` | blocked: the argument k is longer than 1000 characters | not blocked |
| `x {"m":"regex(Sx)","k":"regex(b)"}` | `x {"k":a*1001,"m":a*995}` | blocked: took longer than 100 ms on the argument m | not blocked |

## Line coverage

Measured as rust/INTERFACES.md says (`-C instrument-coverage`, `cargo test -p ksp-mcpkind`). Two tests of the environment of a local server fail in such a build only: the instrumented stand-in adds a variable of its own.

Lines that no test runs:

| File and lines | Why |
| --- | --- |
| answer.rs 107, client.rs 635, index.rs 95 | a closing brace after branches that all return |
| browser_login.rs 181-183, client/stdio.rs 124-126 | `setsid` fails in a new child: it cannot |
| browser_login.rs 186, client/stdio.rs 129 | a program asked for while the program stops |
| browser_login.rs 290, 300 | the listener is gone while its own request is served; its redirect address does not parse |
| browser_login.rs 394 | the accept of a connection fails |
| browser_login.rs 487 | without a terminal the branch that asks is never polled |
| client.rs 290 | an outcome that is no failure is never given to the text of a failure |
| client.rs 339, 387 | a negotiation on the other transport |
| client/session.rs 170 | a place in the queue without its request |
| client/stdio.rs 94 | the read of a pipe fails |
| discover.rs 78, 99 | an address that does not parse, after it was checked |
| kind.rs 93 | `mkdtemp` fails where the work folder was just made |
| kind.rs 418 | a command without a program, which `validate` refuses |
| kind.rs 590 | a stop between the 401 of the connect and this check |
