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
| resp-engine | TLS checks the certificate against the host name | part: `resp::tests::a_tls_target_that_does_not_shake_hands_gets_the_tls_text_and_no_password`; the handshake waits (rustls) |

## connection_string (test/connection-string.test.js)

Every call that the file makes of the reader is in `tests/data/connection-string-cases.json.gz`, made by `tests/data/make-connection-string-cases.mjs`, with the checks and printed forms that it passes as tables. All run in `connection_string::tests::every_call_of_the_javascript_tests_gives_the_same`.

| JavaScript | Test | Rust |
| --- | --- | --- |
| connection-string | readConnectionString, tlsAsked, channelBinding, unusedOptions, unusedNote, hiddenParts | `every_call_of_the_javascript_tests_gives_the_same` |
| connection-string | describe, the texts, laterForm, optionKey, isTlsOption | answers: `the_small_functions_answer_as_node` |
| connection-string | no text of a refusal holds a piece of the string | the same texts, compared exactly |
| connection-string | hiddenParts stays fast and short for a long string | the long strings are in the cases; no time bound |
| connection-string | the mongodb kind keeps uriPieces and passwordParts | a case of the data part, not of this module |

Not in the cases: a string with half of a surrogate pair (rust/DIFFERENCES.md). `requireAuth`, `gssRequired` and `isCaFileOption` have no case in the JavaScript file: `require_auth_and_gss_required_read_their_option`.
