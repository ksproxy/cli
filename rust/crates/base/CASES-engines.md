# Cases of the engines

Each test of the JavaScript files that the recorded answers do not cover, and the Rust test that does. "waits" is a case that needs a package that is not there yet.

## resp (test/resp-engine.test.js)

| JavaScript | Test | Rust |
| --- | --- | --- |
| resp-engine | encodeCommand writes an array of bulk strings with lengths counted in bytes | `encode_command_answers_as_node`, `resp::tests::a_command_with_no_word_is_refused_and_a_word_can_never_start_a_second_one` |
| resp-engine | readReply reads every type of reply from hand-written bytes | `resp::tests::read_reply_answers_as_node` |
| resp-engine | the reader is correct when a reply arrives split at any byte boundary | `resp::tests::a_reply_split_at_any_byte_reads_the_same` |
| resp-engine | the reader keeps its buffer small over many replies and grows it for a large one | `resp::tests::the_reader_keeps_its_buffer_small_over_many_replies_and_grows_it_for_a_large_one` |
| resp-engine | the reader limits the nesting depth and the total size | `resp::tests::the_reader_limits_the_nesting_depth_and_the_total_size` |
| resp-engine | the reader refuses a malformed reply with a fixed text | `resp::tests::a_malformed_reply_is_refused_with_a_fixed_text` |
| resp-engine | formatReply prints the reply as the usual client does, with every special byte escaped | `resp::tests::format_reply_prints_as_the_client_does_with_every_special_byte_escaped` |
| resp-engine | formatReply stops once the text passes maxBytes | `resp::tests::format_reply_stops_once_the_text_passes_the_limit_and_gives_the_start_of_the_whole_text` |
| resp-engine | exchange sends the one command, returns the reply, destroys the socket | `resp::tests::exchange_sends_the_one_command_and_returns_the_reply_and_closes_the_socket` |
| resp-engine | exchange sends AUTH, then SELECT, then the command | `resp::tests::exchange_sends_auth_then_select_then_the_command_each_after_the_answer` |
| resp-engine | a refused AUTH or SELECT ends the call with a fixed text | `resp::tests::a_refused_auth_or_select_ends_the_call_with_a_fixed_text` |
| resp-engine | a server that cannot be reached, closes early or breaks the connection | `resp::tests::a_server_that_cannot_be_reached_closes_early_or_resets_fails_with_a_fixed_text` |
| resp-engine | a reply over the output limit is truncated; a malformed one fails | `resp::tests::a_reply_over_the_limit_is_cut_and_marked_and_a_malformed_one_fails` |
| resp-engine | the time limit and the signal end a call and destroy the socket | `resp::tests::the_time_limit_and_the_stop_signal_end_a_call_and_close_the_socket` |
| resp-engine | TLS checks the certificate against the host name | `resp::tests::tls_checks_the_certificate_against_the_host_name_and_nothing_goes_without_that`, `a_tls_target_that_does_not_shake_hands_gets_no_password` |
| review | several replies in one packet skip no command | `resp::tests::replies_that_come_at_once_skip_no_command` |

## connection_string (test/connection-string.test.js)

Every call that the file makes of the reader is in `tests/data/connection-string-cases.json.gz`, made by `tests/data/make-connection-string-cases.mjs`, with the checks and printed forms that it passes as tables. All run in `connection_string::tests::every_call_of_the_javascript_tests_gives_the_same`.

| JavaScript | Test | Rust |
| --- | --- | --- |
| connection-string | readConnectionString, tlsAsked, channelBinding, unusedOptions, unusedNote, hiddenParts | `every_call_of_the_javascript_tests_gives_the_same` |
| connection-string | describe, the texts, laterForm, optionKey, isTlsOption | answers: `the_small_functions_answer_as_node` |
| connection-string | no text of a refusal holds a piece of the string | the same texts, compared exactly |
| connection-string | hiddenParts stays fast and short for a long string | the long strings are in the cases; no time bound |
| connection-string | the mongodb kind keeps uriPieces and passwordParts | a case of the data part, not of this module |
| review | `{:?}` shows no password, user or option value | `debug_shows_no_password_user_or_option_value` |
| review | `{:?}` names only the options of the fixed lists | `debug_names_only_the_options_of_the_fixed_lists` |

Not in the cases: a string with half of a surrogate pair (rust/DIFFERENCES.md). `requireAuth`, `gssRequired` and `isCaFileOption` have no case in the JavaScript file: `require_auth_and_gss_required_read_their_option`.

## local_folder (the folder functions of src/kinds/local/folder.js)

The JavaScript cases that go through the local kind (`decide`, `callTool`, `scrubOutput`) belong to the parts that have those. Below are the cases of the folder functions.

| JavaScript | Test | Rust (`local_folder::tests::`) |
| --- | --- | --- |
| local-paths (L1) | padded arguments, the 512 and 1000 byte limits, names too long, links, harmless spellings | `a_padded_argument_is_judged_by_what_it_opens`, `a_folder_that_is_too_broad_or_holds_ksproxys_files_is_refused` |
| local-paths (L1) | a directory that cannot be searched | `a_folder_that_cannot_be_searched_cannot_be_examined` (not run as root) |
| local, local-paths | isInside, realish | answers, `realish_follows_links_and_appends_what_does_not_exist`, `realish_is_none_for_every_error_but_a_missing_path` |
| local-paths | cleanPath | `clean_path_drops_relative_entries_and_entries_inside_a_folder` |
| local-paths (L3) | sessionProtected | `session_protected_lists_the_files_then_the_own_folders_once` |
| local, local-paths (B1) | localFolderProblem, the Data spelling | `a_folder_that_is_too_broad_or_holds_ksproxys_files_is_refused`, `the_data_spelling_is_judged_like_the_plain_one_on_darwin` |
| local-pseudo | every case | `a_link_into_proc_dev_or_sys_is_refused`; a `readlink` that throws has no test, since no file gives it |
| protect-local | looksSecret | answers |
| protect-local | protected and secret-looking paths, guardedPaths, review | `protected_and_secret_looking_paths_are_refused` |
| (none) | writtenValues, writtenProblem | `a_written_word_is_checked_with_each_value_it_carries` |
| review | a target without a folder allows no word (rust/DIFFERENCES.md) | `a_target_without_a_folder_allows_no_word` |
| review | a long written word is refused before its parts are made | `a_written_word_that_is_too_long_is_refused_before_its_parts_are_made` |
| local-paths (B2) | a decision checks each distinct argument once | not ported: a count of file calls; the same cache is there |

## file_roots (test/file-roots.test.js)

`checkFileRoots` and the cases through the kinds and the inventory belong to the parts that have those.

| JavaScript | Test | Rust (`file_roots::tests::`) |
| --- | --- | --- |
| file-roots | no roots, then the protected files; accepted paths; missing and outside; only an absolute path without ".." | `no_roots_then_the_protected_files_then_the_form_of_the_path_come_first` |
| file-roots | links by their real path, two roots, a link below a root followed by ".." | `a_path_outside_every_root_and_links_are_judged_by_the_real_path` |
| file-roots | roots that the folder rule refuses, nested roots | `a_root_that_the_folder_rule_refuses_holds_nothing_that_may_be_sent` (the home folder as a root: answers of `localFolderProblem`) |
| file-roots | only a file or a folder; a link directly in a folder | `only_a_regular_file_or_a_folder_without_links_directly_in_it_may_be_named`; a `statSync` that throws has no test |
| file-roots | a folder that cannot be listed | `a_folder_that_cannot_be_listed_is_neither` (not run as root) |
| file-roots | secret-looking names, their order among the checks | `a_secret_looking_name_below_the_root_or_in_a_folder_that_is_sent_is_refused` |
| file-roots | the parts as given and the real parts, the deepest root | `the_parts_as_given_and_the_real_parts_are_both_tested` |

## doctor (the verdicts; the checks of the kinds that use them belong to their parts)

| JavaScript | Test | Rust |
| --- | --- | --- |
| doctor-hooks-services | shown, hiddenOf | answers, `doctor::tests::a_detail_hides_the_secrets_has_no_control_character_and_is_short` |
| doctor-hooks-services | the http check: the status, the fixed reason, a time-out and Ctrl-C | `doctor::tests::an_http_check_says_the_status_and_no_more` |
| doctor-hooks-services | the client checks: a short reason, never the text of the program | `doctor::tests::a_client_check_says_what_went_wrong_without_the_text_of_the_program`, `the_reason_of_a_failure_text_is_the_login_then_a_refusal_then_any_other` |
| doctor-hooks-services | the redis check | `doctor::tests::a_redis_check_wants_pong` |
| http-engine | hideSecrets replaces every value | `http::hide::tests` (answers and three tests) |
| review | a "\\r" at the end of the last line; many hits and many lines are fast | `a_return_at_the_end_of_the_last_line_stays_part_of_it`, `many_overlapping_hits_and_many_lines_are_fast` |

## http, the request reader (test/http-engine.test.js)

| JavaScript | Test | Rust (`http::request::tests::`) |
| --- | --- | --- |
| http-engine | readRequest gives the method, the segments, the query and the body | `a_good_request_gives_the_method_the_segments_the_query_and_the_body` |
| http-engine | every hostile path is refused | `every_hostile_path_is_refused_with_its_short_text` |
| http-engine | a bad request, method, query or body | `a_bad_request_method_query_or_body_is_refused_with_its_short_text`; a cyclic body and a BigInt cannot exist in Rust |
| http-engine | requestWords, reviewWords | answers |
| http-engine | requestRefusal | waits (the session "rules": `allowlist`) |

## http, rule splitting (test/http-engine.test.js, test/http-named.test.js)

| JavaScript | Test | Rust (`http::rule::tests::`) |
| --- | --- | --- |
| http-engine, http-named | splitRule | answers, `a_rule_is_split_the_way_a_request_is` |
| http-named | ruleProblem | answers, `a_bad_rule_says_what_is_wrong_with_it` |
| (kinds) | endingProblem | `an_ending_that_names_nothing_that_is_refused_is_an_error` |
| http-named | ruleEndings, matchRequestNamed | waits (the session "rules": `allowlist`) |

## http, auth and headers, NO_PROXY (test/http-engine.test.js, http-wide.test.js, http-transport.test.js)

| JavaScript | Test | Rust |
| --- | --- | --- |
| http-engine, http-wide | authVariables, authHeader, authProblem, schemePrefix | `http::auth::tests::each_form_of_auth_names_its_variables_and_makes_one_header`, `a_secret_that_cannot_go_into_a_header_skips_the_target_and_is_not_told` |
| http-wide | secretHeadersProblem, extraHeaders | the two tests above and `the_plain_and_the_secret_headers_come_with_names_in_lower_case` |
| http-engine, http-wide | encodedForms | `the_forms_to_hide_hold_the_secret_as_it_is_sent_and_as_a_body_shows_it` |
| http-engine, http-wide | headerNameProblem, headerNameWarnings | answers, `http::header_name::tests` |
| http-engine | validateBaseUrl | waits (the package `url`) |
| http-transport | widenNoProxy | `http::proxy::tests::widen_no_proxy_gives_node_the_reading_that_fetch_had` |

## command (test/command-engine.test.js)

| JavaScript | Test | Rust (`command::tests::`) |
| --- | --- | --- |
| command-engine | the exact argument array, a small environment, an empty private folder removed afterwards | `the_exact_arguments_a_small_environment_and_an_empty_folder_that_goes_afterwards` |
| command-engine | folderPaths, homeInWorkFolder, mode 0700 | `folder_paths_and_home_are_inside_the_working_folder` |
| command-engine | a failing program, one that cannot be started, a file left in the folder | `a_failing_program_and_one_that_cannot_be_started` |
| command-engine | the output limit, also with unread input | `the_output_limit_stops_the_program_at_once_and_marks_the_result` |
| command-engine | an abort, before or during the call | `a_stop_ends_the_program_counts_as_timed_out_and_removes_the_folder` |
| command-engine | the time limit | `the_time_limit_stops_a_program_that_reads_or_does_not_read_its_input` |
| command-engine | input on standard input, never on the command line; /dev/null without | `input_goes_to_standard_input_whole_and_without_it_that_is_dev_null` |
| review | a variable without a value skips the target; `{:?}` of an output shows no text | `http::auth::tests::a_variable_without_a_value_skips_the_target`, `an_output_prints_no_text_of_the_program_with_debug` |
| command-engine | workRoot | answers, `work_root_is_a_private_folder_and_never_a_link_or_a_file` |
| command-engine | run with stopAtLimit and a signal | the tests of `exec` (the session "trunk") |

## http, the body of a reply (test/http-transport.test.js, http-engine.test.js)

The cases that need the request itself wait for `send`.

| JavaScript | Test | Rust (`http::decode::tests::`) |
| --- | --- | --- |
| http-transport | gzip, x-gzip, deflate both ways, several codings and members | `gzip_and_deflate_are_decoded_the_last_coding_first` |
| http-transport | an unknown coding gives the body as it came | `an_unknown_coding_gives_the_body_as_it_came` |
| http-transport | a reply cut short gives its text | `a_reply_that_stops_too_early_gives_the_text_that_node_gives` |
| http-transport | a body that does not decode is cut off | `a_body_that_does_not_decode_is_cut_off`, `what_follows_a_stream_is_read_as_node_reads_it` |
| http-transport | the limit counts decoded bytes; a bomb | `the_limit_counts_decoded_bytes_and_stops_a_bomb` |
| review | a header with a very long name; work without output and a call that is ended; a distance before the start; `{:?}` of a body | `a_header_with_a_very_long_name_takes_no_time_and_no_memory`, `a_reply_that_is_all_work_is_stopped_and_so_is_a_call_that_is_ended`, `a_distance_that_points_before_the_start_is_cut_off`, `a_body_prints_no_text_with_debug` |
| review | very many empty gzip members; damage in the last part of a stream; a check sum before the length | `millions_of_empty_members_are_stopped_soon`, `a_distance_before_the_start_is_seen_at_the_end_of_a_stream_too`, `a_wrong_check_sum_is_seen_before_the_length_has_come` |
| http-transport | br, zstd | waits (brotli-decompressor, ruzstd) |

## http, the TCP connection (net.connect of Node, autoSelectFamily)

`connect_tcp` of `http::tcp` is the only way to open a TCP connection.

| JavaScript | Test | Rust (`http::tcp::tests::`) |
| --- | --- | --- |
| Node | the families take turns | `the_families_take_turns_beginning_with_the_first_and_each_address_once` |
| Node | 250 ms for each address but the last; a refusal goes on at once | `an_address_that_does_not_answer_is_given_up_after_the_wait`, `a_refusal_goes_on_at_once_and_the_first_error_is_given`, `the_last_address_is_waited_for_as_long_as_the_caller_waits` |
| review | a failed connection has the code Node gives it (`http::tcp::code_of`) | `a_failed_connection_has_the_code_that_node_gives_it` |
| Node | a name whose first address is dead | `a_name_whose_first_address_is_dead_is_reached_through_the_next` |

## Open

| What | State |
| --- | --- |
| A reply with more than 5 content codings is refused as `the service could not be reached`, as Node does: in `send`, which reads the header before it makes a `BodyReader` | open: waits for `send` |

## http, the reason of a request that got no reply (test/http-transport.test.js)

| JavaScript | Test | Rust (`http::reason::tests::`) |
| --- | --- | --- |
| http-transport | the fixed reason of the code of the error | answers, `each_code_of_the_list_has_its_fixed_reason_and_no_other_code_has_one`; putting it on the result of a failed request waits for `send` |

## Lines that no test reaches

| Where | Why |
| --- | --- |
| `local_folder::crosses_pseudo_fs`, a link that cannot be read | `lstat` said it is a link and `readlink` then failed: only a change between the two calls gives that |

## string_target (test/redis-uri-env.test.js, sql-uri-env.test.js, sql-user-env.test.js)

The cases through the redis and SQL kinds belong to those parts. `withTarget`: `string_target::an_opened_entry_takes_the_filled_target_and_keeps_the_rest`.

| JavaScript | Test | Rust (`string_target::tests::`) |
| --- | --- | --- |
| redis-uri-env, sql-uri-env, sql-user-env | the rules of an entry with uriEnv | `the_string_names_the_server_and_each_part_has_a_variable_of_its_own`, `an_entry_with_uri_env_is_taken_and_says_whether_it_names_tls`, `the_logins_that_a_kind_names_are_the_ones_that_need_a_password` |
| (kinds) | hiddenEntries | `the_texts_of_a_string_are_hidden_under_names_that_are_no_variable` |

## http, matching (test/http-engine.test.js, test/http-named.test.js)

`tests/data/http-decide-cases.json.gz` holds 4,000 random requests and lists with what Node decides, made by `tests/data/make-http-decide-cases.mjs`, which can make many more (`KSP_HTTP_CASES`).

| JavaScript | Test | Rust (`http::matching::tests::`) |
| --- | --- | --- |
| http-engine, http-named | matchRequestRule, matchRequestNamed, ruleEndings, requestRefusal | answers, `a_rule_matches_the_words_of_a_request` |
| (the whole) | decideRequest with the check of the http kind | `random_calls_are_decided_as_node_decides_them` |
| http-named | every built-in refusal of http stays under a rule that names nothing | `a_refusal_stays_under_every_rule_that_names_nothing` |
| http-named | a rule that names what is refused; the body reason; the rule that matched | `a_rule_that_names_what_is_refused_passes_it_and_the_refusal_says_what_keeps_a_request_out` |
| http-named | the trace of a refusal of a check | `a_marked_decision_keeps_the_marks_of_the_check_that_refused` |
| http-named | the cases of elasticsearch and rabbitmq | belong to their part |

## http::tls

Tests: `http::tls::tests`: the certificate cases of tests/data/make-tls-cases.mjs, each with what Node 24 says to it, random mixes of them (KSP_TLS_CASES), the refusals before and during a handshake, the drop of a stream. `tls::name` is the check of the server's name that Node makes; `http::tls::name::tests`, with 4,000 random cases from Node (tests/data/make-tls-name-cases.mjs).

Open: the CAs of `extraCaFiles` reach the connection through `add_extra_cas`, which `trust` has to call; the reading of `NODE_EXTRA_CA_CERTS` and of the system's CAs has no test with a real handshake; nothing was run against the servers of e2e/.

## http::send

Test: `http::send::tests`: the request on the wire (from test/http-transport.test.js), the forms of a reply, the limits, the time and the stop, a tunnel, and `buildUrl` and `urlAddress` as recorded.

Proxies: `http::proxy::tests` (4,000 random cases from Node 24, tests/data/make-http-proxy-cases.mjs) and the bytes on the wire in `http::send::tests`, as recorded from Node 26, and over TLS.

br and zstd: `http::decode::tests`, with the bodies and what Node 24 gives for them (tests/data/make-http-decode-cases.mjs, which also makes random ones), and bodies with changed bytes (tests/data/make-http-damage-seeds.mjs; KSP_DAMAGED says how many).

Open: `validateBaseUrl` (waits for `checks::check_service_url`), the replies that Node and hyper read differently (not compared at random yet).

## http::fetch (`send/fetch.rs`)

Tests: `http::send::fetch::tests`: 1,500 random requests with what `fetch` of Node 24 puts on the wire (tests/data/make-fetch-cases.mjs), the forms of a reply, a body that stays open, a drop, the compressed bodies of the decoder cases, a proxy, NO_PROXY. The bytes of a plain request to a proxy are those of undici 7 without a tunnel; Node 26 itself was not run.

Recorded with Node 24.24.0. Open: the callers' own cases belong to their parts.

