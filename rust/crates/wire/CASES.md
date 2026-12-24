# The cases of the JavaScript tests of the part wire

Each `test('...')` of the JavaScript files, and the Rust test that covers it. A test without a file is in `src/<file>/tests.rs`. "Part NAME" says that the case is about code of another part, which covers it.

`random_*` are the files `tests/random_*.rs`: random input, whole and broken, against what Node answered. `tests/random/make.sh NAME` makes the input and the answers again.

`replay` is a test of `tests/<file>.rs` that plays again what the JavaScript tests asked of the module, against what Node answered then. `tests/cases/record.sh` records it.

Lines without a test are named at each file.

## test/token.test.js

Recorded answers (`the_recorded_answers`): `expiryWarning`, `sameDigest`, `tokenPath`. Random: `random_token` (6,000 files). Lines without a test: none.

| Case | Covered by |
| --- | --- |
| the constants of the token and its folder, the same for every project | `the_constants_and_the_folder_are_the_same_for_every_project` |
| newToken makes ksp_ and 43 base64url characters, and keeps only its digest, with modes 0600 and 0700 | `a_new_token_keeps_only_its_digest` |
| newToken without a project or with one writes the same file, and a new token replaces the old one | `a_new_token_replaces_the_old_one_for_every_project` |
| checkToken gives each of its six answers | `check_token_gives_each_of_its_answers` |
| a file that cannot be read, or that is not exactly a token record, never lets a token in | `a_file_that_is_no_record_never_lets_a_token_in`, `random_token` |
| a root state folder that is a file makes the token unreadable, not absent | `a_state_folder_that_is_a_file_is_unreadable_and_not_absent` |
| sameDigest compares two digests of any length without throwing | `same_digest_takes_any_length` |
| tokenState gives none, ok, revoked and expired with the record | `token_state_gives_each_state_with_its_record` |
| noteUse writes the last use at most once a minute, in place, and never throws | `a_use_is_written_at_most_once_a_minute_and_in_place` |
| noteUse writes unknown for an address that is not a short printable text | `an_address_that_is_no_short_printable_text_is_unknown` |
| a revoke replaces the file, so a later note of use, which writes in the file it opened, cannot undo it | `a_use_noted_after_a_revoke_cannot_undo_it` |
| revokeToken: none, revoked, already | `revoke_none_revoked_already` |
| tokenLines for each state, never with the token | `the_lines_of_each_state_never_hold_the_token` |
| expiryWarning in the last 30 days only, and not for a revoked or expired token | `the_warning_comes_in_the_last_30_days_only` |
| ksproxy token prints the dates, never the token, and says when there is none | part commands; the lines: `the_lines_of_each_state_never_hold_the_token` |
| ksproxy token revoke: revoked, already, none, from any terminal | part commands; the answers: `revoke_none_revoked_already` |
| ksproxy token and token revoke with a file that cannot be read say so and exit 1 | part commands; the answer: `a_file_that_is_no_record_never_lets_a_token_in` |
| any other word after token, and --project, is a usage error | part commands |
| the usage lists the two token commands and the name default | part commands |
| takeProject takes the name default as no project, and still refuses the flag twice | part commands |
| init --project default writes inventory.json, never projects/default.json | part commands |
| check --project default reads inventory.json, and is refused while projects/default.json exists | part commands |
| status --project default is status without a project: every live session | part commands |
| log --project default reads the default log folder, and is refused while p/default exists | part commands |
| the other inventories still read projects/default.json, for its secret files and its ports, for every command | part inventory |
| a session folder p/default is never a project: the default session is listed once | `ksp-base`, `projects` |
| every write of token.json gives exactly TOKEN_FILE_BYTES bytes, and a note of use never changes the size | `every_write_gives_a_file_of_the_same_size` |
| the largest record there can be fits in TOKEN_FILE_BYTES: times of 27 characters and 64 characters that JSON escapes | `the_largest_record_fits` |
| noteUse writes exactly the length of the file it read, and nothing when the record would not fit in it | `a_use_never_changes_the_size_of_a_strange_file` |
| revokeToken reads the file again just before its rename, and starts over when a new token came in between | `a_revoke_starts_over_when_a_new_token_came_in_between` |
| revokeToken starts over when the file goes between its read and its rename, and then finds no token | `a_revoke_finds_no_token_when_the_file_goes_in_between` |
| revokeToken tries three times; the third revokes the record it read, so a token made after that read fails closed | `the_third_try_of_a_revoke_fails_closed` |

## test/log-format.test.js

Recorded answers (`the_recorded_answers`): `idOf`, `parseLogFormat`. `replay` is `what_the_javascript_tests_asked` in `tests/log_format.rs`: 728 printers of log-format, log-format-cli, golden, audit, audit-extra, log-kind, call-start, review-audit, start-ids, local-audit, web-page-commands, doctor, start-many, listen-origin and own-log, line by line; the lines of two kinds that only a test adds are passed over. Random: `random_printers` (4,000 patterns, 3,000 names, 1,900 printers with entries of broken and wrong types, with calls and labels of own kinds), `the_places_of_every_sign` (all of Unicode). Lines without a test: none.

| Case | Covered by |
| --- | --- |
| the default lines line up over several projects, as in the sample of the plan | `replay` |
| the default line of each kind of event, with one project and with several | `replay` |
| an event that has no line gives null, in every format | `replay` |
| a project that holds a sign a terminal does not show is cleaned in every field and in the name | `replay` |
| with several projects a call without a target shows the project alone, as a line that belongs to no target | `replay` |
| the default project is named default with several projects | `replay` |
| verbose adds the rule and the sizes inside the command | `replay`, `a_verbose_line_asks_for_the_text_of_its_rule` |
| logFields: the cleaned text of every field, or null | `ksp-base`, `audit` |
| logFields of a line that a target says: no status, no duration, the text as the command | `ksp-base`, `audit` |
| every field of a pattern, each padded to its width when another field follows it | `replay` |
| a field may come twice, and the last field is not padded, also when text follows it | `replay` |
| {{ and }} give a brace, and other text stays as it is | `replay`, `the_recorded_answers` |
| each error of a pattern | `the_recorded_answers`, `random_printers` |
| json and the default format | `json_and_the_default_format` |
| values with control characters, bidi signs, {name} and line ends stay one line, cleaned, never read as a pattern | `replay` |
| the status has its colour where it stands: first, in the middle, last, twice, and none when it is cut off | `replay` |
| a narrow terminal cuts the line at its width, and a width that is no integer of at least 2 means 240 | `replay` |
| a line is cut by places: a wide sign takes two, and a cut never leaves half of a sign | `replay` |
| each of the fourteen ranges of wide signs counts two places at both ends and one place just outside | `replay`, `the_places_of_every_sign` |
| a combining mark, a variation selector and a tag sign take no place, and a cut never leaves one without its sign | `replay`, `the_places_of_every_sign` |
| refused calls with wide signs never pass the width of the terminal, plain or coloured | `replay` |
| the name column: names of 9, 10, 40, 41 and 56 characters with several projects | `replay` |
| the name column with one project: at least 10, the target whole | `replay` |
| setNames gives the widths: the smallest before it is called, then the longest chosen names | `replay` |
| a name given for a line replaces the one built from the entry: cleaned, padded, never cut | `replay` |
| a line that a target says: never coloured, cut only at a width it gets, in the default format when the pattern has no command | `replay` |
| json: one object per line, the project first and once, never cut, never coloured | `replay`, `an_entry_is_not_changed_and_the_project_of_the_printer_wins` |
| json: values with control characters are cleaned after JSON.stringify and parse back to what they were | `replay`, `a_json_line_holds_no_sign_of_the_terminal` |
| json: a line that a target says | `replay` |
| a name that the agent chose never passes its column: the status stays at its place | `replay` |
| a made-up target with spaces never reads as a status, with a name column of 40 at 60 columns | `replay` |
| a chosen target of 31 characters under a project of 24 stays whole; a valid target that was not chosen is cut | `replay` |
| the target field is at least 7 wide, so that agent and session line up with short targets | `replay` |
| a made-up name with an emoji is written in plain ASCII before it is cut, so no half of a sign is left | `replay` |
| a target that breaks the rule for target names is never kept whole, however short it is | `replay` |
| maxName lifts the upper width of the name column, so that no name is cut | `replay` |
| a made-up target of wide signs never moves the status out of its place | `replay` |
| json keeps the target as the agent wrote it, whatever its signs | `replay` |
| the target as the last field is cut to its width as well, and not padded | `replay` |
| idOf: the first 8 characters of a callId of 16 lower-case hex characters, else empty | `an_id_is_16_hex_characters`, `the_recorded_answers` |
| {id}: the 8 characters of the callId, as wide as 8 when a field follows it, whole when it is last, empty for a row without one | `replay` |
| {id}: the default layout of a terminal has the column first, blank for a row that is no call | `replay` |
| json lines have no "id": the callId of the entry stays whole, also for a line that a target says | `replay` |
| logFields: the id is the first field, as text, only when it is given | `ksp-base`, `audit` |
| FIELDS: id first, then the others, and each is a field of a pattern | `the_fields_in_their_order`, `the_recorded_answers` |
| the default line ends after DOWN or UP without -v, whatever the kind, and keeps the text with -v | `the_default_line_ends_after_down_or_up_without_verbose`, `replay` |
| without -v every other state line keeps its text | `every_other_state_line_keeps_its_text`, `replay` |
| --log-format and --json give the text of a DOWN and UP line as before, with and without -v | `a_pattern_and_json_give_the_text_of_a_down_and_up_line`, `replay` |

## test/log-format-cli.test.js

| Case | Covered by |
| --- | --- |
| log prints the columns of start with the width of the longest shown target, at least 10 | part commands; the lines: `replay` |
| log with one short target uses the name column of 10 | part commands; the lines: `replay` |
| log with a project names that project in the project field and gives the target as the name | part commands; the lines: `replay` |
| log with a pattern prints only the fields of the pattern | part commands; the lines: `replay` |
| log --log-format json gives the same bytes as --json, with a control sign and no project added | part commands, with `log_rows` |
| log: --json and --log-format together, a flag without a value, twice, or a wrong pattern: exit 2, usage, nothing on stdout | part commands; the errors: `the_recorded_answers` |
| log -n counts only the rows that give a line, over rotated files | part commands, with `log_rows` |
| log: a refused call with a long made-up target does not widen the other lines | part commands; the lines: `replay` |
| log: an empty log file prints nothing, a row with odd values is skipped, and the width is read from the shown rows only | part commands; the row that is left out: `random_log_read`, `replay` |
| log cuts the lines at the width of a terminal and colours the status, read from the stream | part commands; the lines: `replay` |
| log at 80 columns: a made-up target with a fake status inside keeps the real status at its place | part commands; the lines: `replay` |
| log on a terminal: the id of the call first (8 characters of its callId), blank for an entry without one; a pipe has no id column | part commands; the lines: `replay` |

## test/log-files.test.js

The tests of src/log-read.js. Recorded answers (`the_recorded_answers`): `bare`. Random: `random_log_read` (2,500 log folders, 3,000 session files with broken and wrong types). The start of a call without its end: `the_start_of_a_call_is_shown_until_its_end_was_read`. Lines without a test: none.

| Case | Covered by |
| --- | --- |
| log goes on into the rotated files, newest first, when -n asks for more than the current file has | part commands; the rows of a file: `the_rows_of_a_file`, `random_log_read` |
| log does not read a rotated file it does not need | part commands (`showLog` reads the files); the same for the summary: `a_file_that_is_not_needed_is_not_read` |
| log --denied and --json work across files | part commands; the rows: `the_rows_of_a_file`, `random_log_read` |
| log shows rotated files when the current file is missing, and says no log yet only when there is nothing | part commands |
| log ignores a file in the logs folder with another name | part commands; the same for the summary: `a_file_that_is_not_needed_is_not_read` |
| status counts the calls of the session across a rotation | `the_calls_of_the_session_are_counted_across_a_rotation` |

## test/log-kind.test.js

`replay` is that of log-format.

| Case | Covered by |
| --- | --- |
| a log line gets the kind the release gave it, whichever of tool and kind disagree | `replay`; the columns: `ksp-base`, `audit` |
| a target_up line shows the description and the count, the count alone, or the message of an old entry | `replay`; the columns: `ksp-base`, `audit` |

## test/own-log.test.js

`replay` is that of log-format. "`audit`" is `ksp-base`, `audit::tests`. Random: `random_printers`, and `random_log_read` (1,325 sessions with `kinds`, whole and broken).

| Case | Covered by |
| --- | --- |
| a call of an own kind shows its label and its command | `replay`; `audit`: `a_call_of_an_own_kind_shows_its_label_and_its_command` |
| the tool of an own kind decides before the label: such a line is not read as a call of another kind | `replay`; `audit`: the same |
| a label of an own call that has not the shape of a label shows as -- | `replay`; `audit`: `a_label_of_an_own_call_without_the_shape_of_a_label_is_two_dashes` |
| a line of an own call never shows a label of ksproxy: it shows the first signs of its own name | `replay`; `audit`: `a_call_of_an_own_kind_shows_its_label_and_its_command` |
| a line with no tool shows its label when it has the shape of one, else -- | `replay`; `audit`: `a_line_without_a_tool_shows_a_label_that_has_the_shape_of_one` |
| the text of the rule of an own call is asked for under the name of its kind | `audit`: `the_rule_of_an_own_call_is_asked_for_under_the_name_of_its_kind` |
| the selection of a session knows the own kinds that the session names | `log_read`: `the_recorded_answers`, `the_selection_knows_the_own_kinds_that_the_session_names` |
| the history records the rules of the own targets of an inventory, and a reader finds their text | part web (`rules-history.js`) |
| a compaction keeps the records of an own kind, with no inventory to say that it is one | part web (`rules-history.js`) |
| the review server takes a target of an own kind when it gets the list that holds it | `a_target_of_an_own_kind_is_reviewed_with_the_list_that_holds_it` |

own-kinds-review tests the same server in a real start and in `check`: parts start and commands.

## test/reconnect-agent.test.js

The cases on the order of the lines of status (`lineSubjects`). The lines themselves are of the part commands, the other cases of the file of the parts agent and start.

| Case | Covered by |
| --- | --- |
| status lists a selected target that is not open, in the order of the selection | `the_lines_are_in_the_order_of_the_selection`, `random_log_read` |
| a selected target that has no record is skipped, also when it is being connected | `the_lines_are_in_the_order_of_the_selection`, `random_log_read` |
| a repeated kind and name in selected prints one line, the first | `the_lines_are_in_the_order_of_the_selection`, `random_log_read` |
| a record that selected does not name is listed after the ones that it names | `the_lines_are_in_the_order_of_the_selection`, `random_log_read` |
| a session without a usable selected prints the lines of today | `the_lines_are_in_the_order_of_the_selection`, `random_log_read` |

## test/log-follow.test.js

Recorded answers (`the_recorded_answers`): `renamedFile`. Random: `random_logs_are_followed_as_node_follows_them` (2,000 runs of what another process does to a log between two looks: appends of whole, cut, long and broken lines, renames, removals, a shorter file, a folder in its place, late writes into a renamed file, the rotation at a limit). In `tests/random/log-follow.mjs` the timer and the clock of Node are held. The drop and a stop half way: `a_follower_that_is_dropped_ends`, `a_drop_while_the_entries_come_cuts_them`, `a_stop_while_the_entries_come_cuts_them`. Lines without a test: none.

| Case | Covered by |
| --- | --- |
| each entry comes with its place: device, inode and the byte where its line begins | `each_entry_comes_with_its_place` |
| a file renamed by another process between two reads: its rest is read first, then the new file | `the_rest_of_a_renamed_file_is_read_before_the_new_one` |
| a renamed file that cannot be read, or is gone, is left; the new file is read | `a_renamed_file_that_cannot_be_read_is_left` (as root it only checks that the file is read), `the_rest_of_a_renamed_file_is_read_before_the_new_one` |
| renamedFile: a link that leads nowhere is passed over | `a_link_that_leads_nowhere_is_passed_over` |
| a line longer than MAX_LINE_BYTES is dropped whole, and eachLine gives the end of the last whole line | `a_line_that_is_too_long_is_dropped_whole` |
| a file renamed by another process with no new file yet: its rest is read, then the new file when it comes | `a_renamed_file_without_a_new_one_is_read_to_its_end` |
| stop(false) reads nothing more and closes the renamed files it holds | `a_stop_without_a_read_reads_nothing_more`, `a_stop_closes_the_renamed_files` |

## test/review.test.js

Recorded answers (`the_recorded_answers`): `buildRequest`, `parseAnswer`, `judge`. Random: `random_review` (3,000 answers of a model, 500 verdicts, 2,500 requests to the server as raw bytes in pieces, 1,500 replies to `ask_review`). What sends the request is an argument, `Fetch` of ksp-base; the program gives `NodeFetch`, which `the_fetch_of_the_program_asks_a_model` runs against a server.

| Case | Covered by |
| --- | --- |
| the request holds only the model and two messages, with the command as data | `the_golden_request`, `the_recorded_answers` |
| the instructions say that a word written as ?name=value is the query of an HTTP request | `the_golden_request` |
| parseAnswer accepts the object alone or wrapped in text, and tidies the reason | `an_answer_is_an_object_in_any_text`, `random_review` |
| parseAnswer returns null for anything else | `an_answer_is_an_object_in_any_text`, `random_review` |
| askModel posts to chat/completions with the key and returns the answer | `the_model_gets_the_key_in_a_header_alone`, `the_request_goes_under_the_base`, `the_fetch_of_the_program_asks_a_model`; a redirect is an error: `each_failure_of_a_model_is_a_problem` |
| askModel sends no authorization header without a key | `the_model_gets_the_key_in_a_header_alone` |
| askModel reports every failure as a problem without leaking the key | `each_failure_of_a_model_is_a_problem` |
| askModel stops reading an answer that never ends at the size limit | `each_failure_of_a_model_is_a_problem` |
| askModel really stops at the timeout | `a_model_is_stopped_at_its_time_limit_and_by_a_stop` |
| askModel stops at the timeout even when fetch ignores the signal | `a_model_is_stopped_at_its_time_limit_and_by_a_stop` |
| askModel stops when the stop signal fires, and does not start when it already has | `a_model_is_stopped_at_its_time_limit_and_by_a_stop` |
| judge approves only an allow whose certainty is accepted | `the_recorded_answers`, `a_review_without_what_it_accepts_approves_nothing`, `random_review` |

## test/review-socket.test.js

The socket itself (mode, an old file, a link in its place, the texts of its errors) is in `src/unix.rs`. More than the JavaScript tests: `a_client_that_ends_its_side_gets_only_an_answer_that_is_there`, `an_approval_after_the_limit_is_too_late`, `a_server_that_is_dropped_ends_its_reviews_and_its_socket`.

| Case | Covered by |
| --- | --- |
| an approved command comes back approved, and the socket is private | `an_approval_and_a_refusal_come_back` |
| a refusal carries the short reason | `an_approval_and_a_refusal_come_back` |
| the same command is asked once; a failure is asked again | `a_command_is_asked_once_and_a_failure_again` |
| the call budget of a reviewer is enforced | `the_budget_of_a_reviewer_is_kept_over_its_targets` |
| the answer cache keeps the newest 500 commands | `the_newest_500_answers_are_kept` |
| an unknown target and a malformed request are refused | `an_unknown_target_and_a_broken_request_are_refused` |
| a local command is reviewed only for a program the user listed, whatever the request claims | `a_kind_can_refuse_on_the_server_whatever_the_request_claims` |
| a request that is not JSON, too large or never finished gets no approval | `a_request_that_is_broken_too_long_or_too_slow_gets_no_approval` |
| a client that leaves while the model is asked does not upset the server | `a_client_that_leaves_does_not_end_the_review` |
| startReviewServer replaces a stale socket file and fails cleanly when it cannot listen | `an_old_file_is_replaced_and_a_missing_folder_is_an_error`, `a_socket_is_private_and_goes_with_its_listener` |
| askReview never rejects: no socket, a silent server, a bad reply | `an_ask_never_fails` |
| a caller that leaves gets not available at once, also when it has left already, and its connection is closed | `a_caller_that_leaves_gets_no_approval_at_once` |
| close ends a review that is still waiting on the model | `a_close_ends_a_review_that_waits_for_the_model` |
| identical requests at the same time share one model call, one budget unit and one reply | `equal_requests_at_the_same_time_share_one_call` |
| a failed call shared by requests at the same time is not kept for later ones | `a_failed_call_that_was_shared_is_not_kept` |
| a review that throws on the server is answered as not available and the server keeps going | `a_review_that_fails_inside_is_not_available_and_the_server_goes_on` |
| startReviewServer rejects and stops listening when the socket cannot be made private | `a_socket_that_cannot_be_made_private_is_closed` |
| askReview answers not available for a request it cannot write, without connecting | `a_subject_that_cannot_be_written_is_not_sent` |
| askReview accepts an approval only with a real certainty and keeps texts short | `an_ask_never_fails` |

## The other files on reviews

review-audit, review-cli, review-hook-order, review-inventory, review-local, review-start, review-tools and reconnect-review test the parts agent, commands, inventory, local and start.

## test/broker.test.js

Random: `random_broker` (3,000 requests to the server as raw bytes in pieces, with GO and what is close to it; 2,500 answers of a session to `ask_call`, with what the caller sent after its request). More than the JavaScript tests:

- `whatever_the_moment_a_call_marked_not_sent_never_ran_and_no_other_is_lost`: 3,000 calls with random limits, leaves and stops of the session. Each ran at most once; one marked not sent never ran, and every other one ran.
- `a_go_that_cannot_be_written_is_not_sent`, `an_acknowledgement_that_is_cut_is_not_sent`, `a_call_without_any_time_is_not_sent`: stricter than Node, in `DIFFERENCES.md`.
- `a_server_that_is_dropped_ends_as_a_closed_one`.

| Case | Covered by |
| --- | --- |
| the fixed texts are defined once and a refusal names the target when it can | `the_limits`; the texts: `ksp-base`, `broker` |
| a good call reaches the handler with the request and a signal, and its answer comes back; the socket is private | `a_call_reaches_the_handler_and_its_answer_comes_back` |
| a handler that throws, rejects or answers with a wrong shape is a refusal with the fixed text, never the error | `a_handler_that_fails_is_a_refusal_with_the_fixed_text`; an answer of a wrong shape cannot be written in Rust |
| a request with a wrong shape is refused by the server before the handler | `a_request_that_is_no_call_is_refused_before_the_handler`, `random_broker` |
| the server reads one request per connection across chunks, and ignores what follows the newline | `one_request_is_read_across_pieces_and_what_follows_is_not`, `random_broker` |
| an oversized request is refused by the client without sending, and dropped by the server | `a_request_that_is_too_long_is_not_sent_and_not_read` |
| an oversized answer is replaced by the server and refused by the client | `an_answer_that_is_too_long_is_replaced`, `the_answer_is_counted_in_bytes_and_the_acknowledgement_does_not_count` |
| the client counts the bytes of the answer, not its characters, over many chunks | `the_answer_is_counted_in_bytes_and_the_acknowledgement_does_not_count` |
| a malformed answer, an empty one and a closed connection are refusals | `an_answer_that_is_none_is_a_refusal`, `random_broker` |
| no socket is a refusal | `no_socket_is_not_sent` |
| the client gives up at its time limit, also on a server that trickles bytes | `the_caller_gives_up_at_its_limit` |
| the server drops a client that does not finish its request in time | `the_time_limit_covers_the_whole_request` |
| the time limit covers the whole request, so a client that sends a byte now and then is dropped too | `the_time_limit_covers_the_whole_request` |
| the server takes at most 64 connections at once | `at_most_64_connections_are_taken` |
| 64 clients that send a line and never close do not stop a 65th call: the server closes each one after its answer | `clients_that_never_close_give_their_place_back_after_the_answer` |
| a client that does not read a large answer is dropped requestTimeoutMs after the answer, so it gives its place back | `a_client_that_does_not_read_its_answer_is_dropped` |
| sendAndClose destroys a connection whose answer is never sent once waitMs has passed, and clears its timer on close | `a_client_that_does_not_read_its_answer_is_dropped`, `clients_that_never_close_give_their_place_back_after_the_answer` |
| a client that sent its line and waits for a long call keeps its place, and gets the answer | `a_long_call_keeps_its_place_past_the_time_for_a_request` |
| closing the server mid-call ends the call as a refusal, aborts the handler, removes the socket, and does not wait | `a_close_ends_a_running_call_as_no_answer`; the handler that it stopped is waited for, `STOP_HANDLER_WAIT` at most: `a_close_waits_a_short_time_for_the_handlers_that_it_stops` |
| a handler that answers after its client left does not upset the server | `a_client_that_leaves_does_not_end_its_call_and_gives_its_place_back` |
| callSocketOpen says whether something accepts a connection on the socket | `an_old_file_is_replaced_and_a_missing_folder_is_an_error`; `ksp-base`, `broker` |
| startCallServer replaces a stale socket file and fails cleanly when it cannot listen or chmod | `an_old_file_is_replaced_and_a_missing_folder_is_an_error`; the mode: `a_socket_that_cannot_be_made_private_is_closed` in `src/unix.rs` |
| the session acknowledges a call that asks for it, and runs it only on GO | `a_call_that_asks_for_it_runs_only_on_go` |
| with acks, the acknowledgement is read and left out, also when it comes in pieces | `the_acknowledgement_is_read_in_pieces_and_left_out` |
| with acks, a call the session never read is marked not sent; without acks only an unopened connection is | `an_answer_that_is_none_is_a_refusal`, `the_caller_gives_up_at_its_limit` |
| with acks, a call over MAX_CONNECTIONS that the session drops unread is marked not sent | `at_most_64_connections_are_taken` |
| a call whose caller left before GO is never run | `a_call_without_its_go_is_dropped_unrun`, `whatever_the_moment_...` |
| a caller that leaves before its GO answers at once and sends none: with acks the call is marked not sent | `a_caller_that_leaves_before_its_go_sends_none` |
| a caller that leaves after its GO does not stop the call: the session ends it, and nobody gets the answer | `a_caller_that_leaves_after_its_go_does_not_stop_the_call` |
| a caller that has left already sends nothing, and one that got its answer listens to its signal no more | `a_caller_that_leaves_before_its_go_sends_none`; no listener stays, as the wait is a future that is dropped |
| a caller that asks for no acknowledgement, an older ksproxy mcp, gets the answer line alone | `a_wait_that_is_no_positive_number_asks_for_nothing_and_a_long_one_is_capped` |
| a call acknowledged but given no GO is dropped unrun: none, another line, or a long line | `a_call_without_its_go_is_dropped_unrun` |
| a wait that is not a positive number asks for no acknowledgement, and a long one is capped | `a_wait_that_is_no_positive_number_asks_for_nothing_and_a_long_one_is_capped` |
| a line that is not a call is never acknowledged, so it cannot hold a place waiting for GO | `a_request_that_is_no_call_is_refused_before_the_handler` |
| with acks, askCall asks for the acknowledgement with its own wait, and the handler never sees ackWaitMs | `the_acknowledgement_is_read_in_pieces_and_left_out`, `a_call_reaches_the_handler_and_its_answer_comes_back` |
| with acks, an older session that answers without an acknowledgement is read as before | `an_answer_without_an_acknowledgement_is_read_as_before` |
| with acks, an acknowledgement still unread at the time limit gets no GO: the call is marked not sent | `an_acknowledgement_after_the_limit_gets_no_go` |
| a GO already waiting when the wait of the session ends is read first, so the call runs | `a_go_that_waits_when_the_time_is_over_is_read_first`, `a_go_that_comes_as_the_time_ends_is_found_by_one_more_look`, `a_go_within_the_margin_after_the_wait_runs_the_call` |
| a stop runs a call whose GO was already sent, with the stopped signal, and drops one that gets none | `a_stop_runs_a_call_whose_go_was_sent_and_drops_one_without` |
| at a stop, a GO that came while the session was busy past STOP_GO_WAIT_MS is read first, so the call runs | `at_a_stop_a_go_that_came_while_the_session_was_busy_is_read_first` |
| with acks, the acknowledgement does not count toward the answer limit | `the_answer_is_counted_in_bytes_and_the_acknowledgement_does_not_count` |
| during a stop no call is acknowledged, and no connection is taken | `during_a_stop_no_call_is_acknowledged_and_no_connection_taken` |
| with acks, a caller that was frozen past its limit reads the acknowledgement late and sends no GO | `the_clock_is_asked_at_the_acknowledgement` |
| after close() and a call that settles later, no timer of the server is left: the process ends by itself | no timer exists in Rust: each limit is part of the future of its connection, which `close` waits for |
| after the client left and a call that settles later, no timer of the server is left: the process ends by itself | as the case before |
| sendAndClose of a connection that is already destroyed writes nothing, starts no timer and listens to nothing | a connection that is closed has no task any more |

## The other files on brokered calls

broker-core, broker-mcp-audit, broker-start, output-limit and output-limit-start test `answerCall`, the tools and the start: parts agent and start. What they need of this part: 16 MiB of an answer pass whole (`an_answer_that_is_too_long_is_replaced`), a 65th call is not sent (`at_most_64_connections_are_taken`).

## test/control.test.js

Random: `random_control` (2,500 requests to the server as raw bytes in pieces, 2,500 answers of a server to `ask_control`). More than the JavaScript tests: `a_server_that_is_dropped_ends`, `a_client_that_does_not_read_is_dropped_after_the_end`, `a_long_handler_leaves_its_client_the_whole_time_to_read`, `nothing_is_sent_after_the_handler_ended`. start-screen-control and reconnect-cli test the parts start, screen and commands.

| Case | Covered by |
| --- | --- |
| a request and its answers arrive in order, and the socket is private | `an_answer_arrives_in_order_and_the_socket_is_private` |
| an end with 1 is passed on | `an_answer_arrives_in_order_and_the_socket_is_private` |
| the limits are the ones of the plan | `the_limits` |
| a request that is not exactly the reconnect of a name gets one error answer, and handle is never called | `a_request_that_is_not_exactly_one_gets_one_error`, `random_control` |
| a request line of exactly the limit is read | `a_request_that_is_not_exactly_one_gets_one_error` |
| only the first line is a request: what follows it is ignored | `a_request_that_is_not_exactly_one_gets_one_error` |
| a request that arrives in pieces is parsed once its line is whole | `a_request_in_pieces_is_read_once_its_line_is_whole` |
| no whole line within requestTimeoutMs closes the connection, and handle is never called | `a_client_without_a_whole_line_is_dropped` |
| a client that closes without a line is dropped at once | `a_client_without_a_whole_line_is_dropped` |
| a message over the line limit is not sent and says so; the next one arrives | `a_message_over_the_limit_is_not_sent_and_says_so`; what is no message cannot be written in Rust |
| a handle that throws or rejects ends the answer with end 1; one that returns leaves the connection to close | `a_handler_that_fails_ends_with_1_and_harms_no_other` |
| a throw before the first await also ends with end 1 | `a_handler_that_fails_ends_with_1_and_harms_no_other` |
| close during a handle aborts its signal, drops the connection, and removes the file | `a_close_tells_the_handler_and_drops_the_connection` |
| a client that leaves does not stop the handle, and its later messages say they were not sent | `a_client_that_leaves_does_not_stop_the_handler`, `clients_that_leave_while_the_handler_is_silent_give_their_place_back` |
| at most MAX_CONTROL_CONNECTIONS connections are open at once | `at_most_8_connections_are_open_at_once` |
| an old file at the path is removed first | `an_old_file_is_replaced_and_a_missing_folder_is_an_error` |
| the server fails cleanly when it cannot listen, and when it cannot make the socket private | `an_old_file_is_replaced_and_a_missing_folder_is_an_error`; the mode: `a_socket_that_cannot_be_made_private_is_closed` in `src/unix.rs` |
| askControl says refused when nothing listens | `an_old_file_is_replaced_and_a_missing_folder_is_an_error` |
| askControl ends with closed on an answer that is not one of the five shapes | `an_answer_of_another_shape_ends_as_closed`, `random_control` |
| askControl ends with closed on a line over the limit, whole or not | `an_answer_of_another_shape_ends_as_closed` |
| askControl ends with closed and drops the connection when over the limit is held with no newline and the server stays open | `an_answer_of_another_shape_ends_as_closed` |
| askControl ends with closed when the connection ends without an end, and ignores what follows an end | `an_answer_without_its_end_is_closed_and_nothing_after_an_end_is_read` |
| askControl ends with closed, and drops the connection, when onMessage gives false | `a_message_that_the_command_cannot_take_ends_the_answer` |
| askControl sends exactly the request line | each test with `says` |
| a connection that breaks after the connect is closed, not refused | `an_answer_without_its_end_is_closed_and_nothing_after_an_end_is_read` |
| after close() and a handle that settles later, no timer of the server is left: the process ends by itself | no timer exists in Rust: each limit is part of the future of its connection, which `close` waits for |
| after the client left and a handle that settles later, no timer of the server is left: the process ends by itself | as the case before |

## test/listen-status.test.js

Recorded answers (`the_recorded_answers`): `listenerLines`, `readListener`. Random: `random_listen_status` (5,000 files with broken and wrong types). That status prints these lines after the sessions is a case of the part commands. Lines without a test: none.

| Case | Covered by |
| --- | --- |
| status prints the listener, the token and each client after the sessions | `the_listener_the_token_and_each_client` |
| status writes 1 wrong token for one and N wrong tokens for more | `the_listener_the_token_and_each_client` |
| status says https when the listener uses TLS | `the_listener_the_token_and_each_client` |
| status names each state of the token | `each_state_of_the_token` |
| status --project prints the same listener lines | part commands; the lines are the same for every project, as `listen_dir` is |
| status prints nothing of the listener for a dead pid, a bad file or a wrong shape | `a_dead_listener_and_a_wrong_shape_give_nothing`, `random_listen_status` |
| status cleans every text of the file before it is printed | `every_text_is_cleaned` |
| readListener asks live whether the listener runs, with its pid and start time | `live_gets_the_pid_and_the_start_time` |
| readListener does not wait on a named pipe in the place of listen.json | `a_pipe_in_the_place_of_the_file_is_not_waited_for` |
| status says what expose serves of each project, cleaned; counts of another shape are left out | `status_says_what_expose_serves_of_each_project` |

## test/listener-lines.test.js

The tests are in `src/listener_lines/tests.rs`, with recorded answers (`the_recorded_answers`).

| Case | Covered by |
| --- | --- |
| projectUrl: the default and a project on the first address without a zone | `the_url_of_a_project_is_on_the_first_address_without_a_zone` |
| the lines of a listener: what it listens on, a new token once, then its dates and addresses | `a_new_token_is_shown_once_and_then_its_dates_and_addresses` |
| a new token is not made without a terminal | `a_new_token_is_not_made_without_a_terminal` |
| a typed line: empty, another word, new-token, without a terminal, and a token that cannot be made | `a_typed_line_asks_for_a_new_token` |
| the events of the listener | `the_events_of_the_listener` |
| the expiry warning: at the start and on each tick, none without a token | `the_expiry_warning_comes_at_the_start_and_on_each_tick` |
| checkListen: the address, the TLS files, the other listener and the token, in this order | `the_checks_before_it_listens_come_in_order` |

## test/listen.test.js

The tests are in `src/listen/tests.rs` and `src/listen/tests/server.rs`. Recorded answers (`the_recorded_answers`): `parseListen`, `allowedHosts`, `clientName`, `listenPath` (82). Random: `random_listen` (12,000 raw requests, whole and broken, in pieces and two at once, byte by byte against the listener of Node), `the_words_of_a_chunked_body` (every short extension of a chunk and every short `Transfer-Encoding`, 10,696). Lines without a test: one, the end of the loop in `head` of `src/listen/serve.rs`: the first part of a request is always its head.

| Case | Covered by |
| --- | --- |
| parseListen accepts loopback and private addresses of this machine, and writes each in one form | `the_recorded_answers`, `this_machine_has_its_loopback_address`, `an_ipv6_address_of_the_system` |
| allowedHosts: the address with its port, IPv6 in brackets without a zone, and localhost for a loopback address | `the_recorded_answers` |
| clientName: name and version, printable ASCII only, at most 64 characters, else unknown | `the_recorded_answers` |
| clientBook: open connections, wrong tokens, the block, the refused events, names, calls and the record limit | `the_book_counts_connections_wrong_tokens_names_and_calls` |
| every row of the HTTP table, in the order of the table | `each_check_in_its_order`, `random_listen`; what `handleMessage` answers is a case of the part agent |
| a wrong token counts toward the block of the address; a blocked address gets 429 even with the right token | `wrong_tokens_block_their_address`, `wrong_tokens_at_the_same_time_are_blocked_too` |
| a revoked, expired or unreadable token, or none, is refused at the next request and never counts toward the block | `a_token_that_does_not_count_any_more_blocks_nobody` |
| the client record, the connected event and listen.json: its contents, its mode, its updates and its removal | `listen_json_shows_the_clients_and_goes_at_the_close` |
| a listen.json of a dead pid, of a reused pid, or one that cannot be read, is replaced | `a_claim_replaces_what_is_no_live_listener_and_goes_with_its_drop` |
| without ps, listen.json has no processStartedAt and still names the pid | `without_a_start_time_the_file_names_the_pid_alone` |
| a listen folder that cannot be made: the start fails with cannot write, and nothing listens | `a_folder_that_cannot_be_made_is_an_error`, `a_start_that_fails_gives_its_claim_back` |
| an address in use: the start fails and closes what it opened | `a_start_that_fails_gives_its_claim_back` |
| 64 connections are served; server.maxConnections closes the 65th at once, and two addresses share the limit | `connections_over_a_limit_are_closed_unread`; the number 64: `the_limits` |
| a request that is not complete within requestMs is cut, and an idle connection is closed after idleMs | `a_slow_request_is_cut_and_an_idle_connection_closed` |
| an aborted body or an onEvent that throws cuts only that request | `a_request_that_fails_inside_harms_no_other` |
| TLS with the owner's certificate | `tls_with_the_certificate_of_the_owner` |
| TLS material that cannot make a server: the start fails, and listen.json is released before the error is thrown | `tls_material_that_makes_no_server_gives_the_claim_back` |
| an IPv6 loopback address: the bound text in brackets and its Host | `an_ipv6_address_has_brackets` (passed over on a machine without `::1`, as in Node), `an_ipv6_address_of_the_system` |
| tools/list and tools/call through /p/shop/mcp reach shop's ssh and brokered targets, /p/ops/mcp reaches only ops | the environment of each project: `each_project_gets_its_own_environment`; the origin and the stop of a call: `running_calls_have_a_limit_and_outlive_their_client`, `the_close_waits_for_a_running_call_and_then_cuts_it`; the tools need the parts agent and start: a test of a node branch |
| a client that asks server/discover before initialize is connected with the name of its _meta | `a_client_is_named_by_its_meta_or_its_user_agent` |
| a request with the client in its _meta names it, whatever its method | `a_client_is_named_by_its_meta_or_its_user_agent` |
| a client that no message names is shown by its User-Agent, cleaned, until a message names it | `a_client_is_named_by_its_meta_or_its_user_agent` |
| clientBook: programs behind one address keep their own names, told apart by the User-Agent | `programs_behind_one_address_keep_their_own_names` |
| clientName: a short name of a long text does not keep the long text in memory | a name of Rust is a copy of its own, never a view of the long text |

The parser is `ksp_wire::http`, for the page server too: its limits are in `tests/http_parser.rs`, and `tests/random_http.rs` holds 12,000 random heads against a Node server with the options of `src/web/server.js`.

## test/listen-limits.test.js

| Case | Covered by |
| --- | --- |
| the limits of running calls and of the connections of one address are 16 each, and close waits at most 5 seconds | `the_limits` |
| close ends the wait for a running brokered call at once, as ksproxy mcp does at its end; a second close waits for the same close | with the parts agent and session: `the_close_ends_the_wait_for_a_running_brokered_call` in `session-tests/tests/listen.rs`; the listener alone: `the_close_waits_for_a_running_call_and_then_cuts_it`, `a_call_that_ends_at_the_stop_gets_its_answer_out` |
| at maxCalls running calls, a request gets 503 after the token and before its body; a call whose client left still counts until it ends | `running_calls_have_a_limit_and_outlive_their_client` |
| a request whose body comes after the last free place was taken gets 503 as its message would be handed on | `running_calls_have_a_limit_and_outlive_their_client` |
| Expect: 100-continue: 100 Continue comes only after the token, the call limit, the content type and the declared size | `a_client_is_told_to_continue_only_after_the_checks` |
| the 17th open connection of one address is closed at once, before a byte is read | `connections_over_a_limit_are_closed_unread` |
| a socket with no address, such as one the peer has already reset, is closed before it is counted | an accept gives the address with the connection: there is none without |
| refused events: the first wrong token at once, the others at the next report, at most 10 addresses by name and one event for the rest | `refused_events_wait_for_the_report_and_name_ten_addresses` |
| refused events have an overall bound: 500 new addresses give at most 10 events before the first tick, then 11 | `many_new_addresses_give_few_events` |
| the report timer runs every wrongWindowMs while the listener runs, and an onEvent that throws does not stop it | `the_report_timer_goes_on_after_an_event_that_fails` |
| a full client book drops the record seen first that is neither blocked nor connected, then one not connected, then the first | `a_full_book_drops_the_first_that_is_idle` |
| listen.json is claimed with an exclusive create before anything listens; a file in the way that is not a live listener is moved aside once | `a_claim_replaces_what_is_no_live_listener_and_goes_with_its_drop`, `listen_json_shows_the_clients_and_goes_at_the_close` |
| two starts that find the same dead listen.json: only one claim is made, the other is refused | `of_two_starts_only_one_makes_the_claim` |
| the close removes listen.json only while it names this process, and a later write that fails leaves the listener running | `a_claim_removes_only_its_own_file_and_writes_nothing_after_its_release`, `a_write_that_fails_leaves_the_listener_running` |

## test/listen-origin.test.js

| Case | Covered by |
| --- | --- |
| entries written for a call with an origin carry from and client; without one they are as before | the origin that the listener gives: `running_calls_have_a_limit_and_outlive_their_client`; the entries: part agent, and a test of a node branch |
| start copies a valid origin into its entry and drops an invalid one, and the call still runs | part start |
| the call socket request carries origin only when given, and a server accepts it with or without | the tests of broker |
| the log line shows from after the target, and leaves a line without from as it was | `what_the_javascript_tests_asked` in `tests/log_format.rs`, which replays this file too |
| log --from keeps only the entries of that address, with --denied, --json and -n | part commands |
