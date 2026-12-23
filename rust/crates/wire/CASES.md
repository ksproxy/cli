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

Recorded answers (`the_recorded_answers`): `idOf`, `parseLogFormat`, `placesOf`. `replay` is `what_the_javascript_tests_asked` in `tests/log_format.rs`: 702 printers of log-format, log-format-cli, golden, audit, audit-extra, log-kind, call-start, review-audit, start-ids, local-audit, web-page-commands, doctor, start-many and listen-origin, line by line; the lines of two kinds that only a test adds are passed over. Random: `random_printers` (4,000 patterns, 3,000 names, 1,900 printers with entries of broken and wrong types), `the_places_of_every_sign` (all of Unicode). Lines without a test: none.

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
| log: an empty log file prints nothing, a row with odd values is skipped, and the width is read from the shown rows only | part commands; the row that is left out **waits**: `audit::log_fields` of `ksp-base` must give None where Node throws (`{"toString":1}` as a text) |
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
