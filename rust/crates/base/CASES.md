# Cases of the trunk

Each test of the JavaScript files that the recorded answers do not cover, and the Rust test that does. A row "answers" is covered by the recorded function.

| JavaScript | Test | Rust |
| --- | --- | --- |
| test/audit.test.js | clip cuts to the limit and marks the cut with an ellipsis | `text::clip_answers_as_node`, `text::clip_keeps_the_length` |
| test/audit.test.js | sanitizeForTerminal escapes bidi marks, zero-width characters and the BOM | `text::sanitize_escapes_bidi_marks_zero_width_characters_and_the_bom` |
| test/audit.test.js | sanitizeForTerminal escapes with lower-case four digit hex | the same |
| test/cut-help.test.js | sizeText gives bytes below 1 KiB, one decimal below 10 of a unit, and no decimal from 10 up | `text::size_text_answers_as_node`, `text::size_text_gives_one_decimal_below_10_and_none_from_10_up` |
| test/json-place.test.js | all from `a mistake on the first line` to `empty containers and nested documents are valid` | `json_place::json_error_place_answers_as_node` |
| test/json-place.test.js | a text nested 200,000 deep does not throw | `json_place::a_deep_text_does_not_overflow` |
| test/json-place.test.js | the answer holds numbers only, never text of the file | the type: `Place` holds two numbers |
| test/json-place.test.js | the place is the written place, and the place that Node gives | `json_place::json_error_place_answers_as_node` |
| test/json-place.test.js | repeatedKey gives the second place; gives null | `json_place::repeated_key_answers_as_node` |
| test/json-place.test.js | repeatedKey goes through a text nested 200,000 deep | `json_place::repeated_key_goes_through_deep_and_wide_texts` |
| test/json-place.test.js | repeatedKey never throws for a text that is not JSON | `json_place::a_text_cut_anywhere_does_not_panic` |
| test/opening-line.test.js | the late OPENING line | `opening_line::the_late_line_is_shown_after_ms_and_never_after_the_end` |
| test/opening-line.test.js | the line waits for a question of the terminal | `opening_line::an_open_that_ends_during_a_question_shows_nothing`; the part with the real terminal is for the crate that writes the terminal |
| test/opening-line.test.js | a timer that fires while a question is open starts again | `opening_line::the_time_of_a_question_does_not_count` |
| test/opening-line.test.js | the signal of the open | `opening_line::no_line_after_a_stop` |
| test/opening-line.test.js | now: the line at once | `opening_line::now_shows_at_once_after_a_question_and_never_twice` |
| test/self.test.js | runEntry inside a program file (three tests) | `self_part::the_part_is_taken_out_of_env`; the running of a part is for the program crate |
| test/self.test.js | from npm and from the tree; ownFile; runEntry from npm; bin/ksproxy.js | not ported: the Rust program is always the program file and has no script files |
| test/json-depth.test.js | all | `shared::too_deep_counts_every_object_and_array`, `shared::too_deep_does_not_recurse`; a cycle cannot be written in Rust |
| test/escaped-forms.test.js | jsonForms, jsonBodyForms | `shared::json_forms_answer_as_node`, `shared::json_forms_only_where_they_differ`; the tests of the kinds are for their parts |
| test/secret-like.test.js | echoForms | `shared::echo_forms_gives_the_token_the_key_and_the_encodings`; secretLike and the others are of `secret-sources`, not of this file |
| test/server-change.test.js | serverAddressOf: the address, its host lower-cased | `server_change::a_host_is_written_as_node_writes_it` (a table of Node's URL) |
| test/server-change.test.js | serverAddressOf: null without uriEnv | `server_change::an_address_is_kept_only_for_a_string_of_postgres_mysql_and_redis` |
| test/server-change.test.js | serverMoved | `server_change::server_moved_answers_as_node` |
| test/paths.test.js | expandHome; configDir and inventoryPath; state, session and socket dirs; the logs folder | `paths::functions_of_env_answer_as_node`, `paths::home_and_data_volume` |
| test/paths.test.js | socketPath; reviewSocketPath, controlSocketPath, askSocketPath; sshBin and kubectlBin | the same, `paths::a_socket_path_that_is_too_long_says_so` |
| test/paths.test.js | ensureDir; writeFileAtomic (two tests) | `paths::ensure_dir_makes_the_folders_with_mode_0700`, `paths::write_file_atomic_replaces_and_leaves_no_temporary_file` |
| test/paths-extra.test.js | both | `paths::write_file_atomic_replaces_and_leaves_no_temporary_file`; a `keep` that throws cannot be written in Rust |
| test/paths.test.js | the agent's side cannot reach the control socket | for the crate of the agent side |
| test/session.test.js | write then read; readSession is null; liveSession; clearSession | `session::a_session_is_written_and_read` |
| test/session.test.js | isLive; detects a reused pid; processStartTime | `session::a_session_lives_while_its_process_is_the_same` |
| test/session-extra.test.js | JSON that is not an object | `session::a_session_is_written_and_read` |
| test/session-extra.test.js | psEnv; parseLstart | `session::answers_as_node` |
| test/session-extra.test.js | processStartTime is the same whatever TZ is | `ps_env` gives TZ and `parse_lstart` reads UTC without a time zone of the machine: nothing of the process's TZ is read |
| test/session-extra.test.js | EPERM; commandLine (two tests); pidGone | `session::a_session_lives_while_its_process_is_the_same`, `session::a_command_line_is_given_whole`, `session::a_pid_is_gone_only_when_no_process_has_it` |
