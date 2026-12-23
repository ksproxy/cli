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
| test/started.test.js | without a list noted writes nothing; the list of this process | `started::the_list_is_written_only_while_a_program_is_in_it` |
| test/started.test.js | a list that cannot be written | `started::a_list_that_cannot_be_written_breaks_nothing` |
| test/started.test.js | endListed | `started::end_kills_what_is_listed` |
| test/started.test.js | process.exit; Ctrl-C and the signals with no listener; a signal after the last program | `started::the_listed_programs_end_with_the_process`, `started::a_claimed_signal_is_left_to_its_listener` |
| test/started.test.js | an error that nothing caught | the guard of `open_list` runs while a panic unwinds |
| test/started.test.js | a signal that another part hears | `started::a_claimed_signal_is_left_to_its_listener`; a signal emitted by hand has no form in Rust |
| test/started.test.js | the leftovers; two clean-ups at once; taken over before ended; in two lists | `started::leftovers_are_ended_and_said_in_one_line`, `started::a_list_is_taken_over_and_a_program_ended_once` |
| test/started.test.js | a kubectl proxy and a shared ssh connection | `started::a_program_without_a_group_is_proved_by_its_command_line` |
| test/started.test.js | live owner; another program now; never the first process or this one | `started::what_is_not_proven_is_left_alone` |
| test/started.test.js | a helper of a gone leader; SIGTERM ends a leader whose helper stays | `started::a_helper_of_a_gone_leader_is_said_and_not_ended` |
| test/started.test.js | a broken file, another version, another computer | `started::only_a_list_of_this_version_and_machine_is_taken` |
| test/started.test.js | born, and where no born can be read | `started::born_speaks_before_the_start_time` |
| test/started.test.js | a file that cannot be taken over; a helper that ps cannot list; when ps cannot tell; the one that removes the old list has it | not written: they need a folder without write rights (the tests run as root) or a changed PATH or unlink of the whole process |
| test/started.test.js | run of exec lists the group | `exec` tests |
| test/started.test.js | tunnel, MCP server, ssh master, kubectl proxies, browser, local target, doctor, portforward, start | for the crates that start those programs |
| test/exec.test.js | stdout, stderr and the exit code; maxBytes; arguments and no shell; spawn failure; onSpawn | `exec::output_and_the_exit_code_are_captured`, `exec::the_output_is_cut_at_the_limit_and_the_tail_is_kept`, `exec::a_program_that_cannot_start_is_reported`, `exec::on_spawn_gets_the_pid_in_every_mode` |
| test/exec.test.js | cutOff; times out; the grandchildren (three tests) | `exec::a_held_output_is_left_after_the_grace`, `exec::the_group_of_a_program_ends_with_it` |
| test/exec-extra.test.js | a spawn that throws; inherit; SIGKILL after the timeout; the grace period | `exec::a_program_that_cannot_start_is_reported`, `exec::a_time_limit_ends_a_program_that_ignores_sigterm`, `exec::a_held_output_is_left_after_the_grace` |
| test/exec-extra.test.js | a timeout that fires after the process group is gone | not written: needs a program that leaves its group; the loop has one path for it |
| test/exec-input.test.js | all | `exec::input_is_written_whole_to_a_pipe`, `exec::a_program_that_cannot_start_is_reported` |
| test/exec-terminal.test.js | all | `exec::with_terminal_the_program_shares_the_group_and_the_streams`, `exec::a_stop_kills_the_program_before_or_during_the_run`, `exec::the_output_is_cut_at_the_limit_and_the_tail_is_kept`; keepStdout has no form: `stdout` is always the bytes |
| (review) | a program that became another user refuses the signals: the run ends at once with `kill EPERM`, not when the program does | `exec::a_run_ends_when_its_program_refuses_the_signal` (the refusal is made in the test). The real case, by hand, as root: a small program that does `setresuid(0,0,0)` and sleeps 9 s, mode 4755; `exec::a_run_ends_at_its_time_limit_when_the_program_became_another_user` (`--ignored`) run as `nobody` with `KSP_TEST_OTHER_USER` set to it: `kill EPERM` after 1.0 s. With a program that becomes root and waits for a helper of the user `nobody`, ending 20 ms after it with code 5: that code, `timed_out`, after 1.0 s (`exec::a_program_that_refuses_the_signal_has_a_moment_to_end` makes it) |
| test/rules-id.test.js | canonicalJson; ruleAtOf (two tests); ruleAtPlace | `rules_id::answers_as_node`, `rules_id::keys_are_sorted_as_javascript_sorts_them`, `rules_id::a_decision_names_its_rule`, `rules_id::a_rule_at_names_a_place` |
| test/rules-id.test.js | rulesId; targetRulesId | `rules_id::the_ids_are_those_of_node` |
| (review of started and exec) | a started program has no terminal; the end while others start; a signal heard by another or claimed; raw mode | `started::a_listed_program_cannot_reach_the_terminal`, `started::no_program_stays_when_the_end_comes_while_others_start`, `started::a_signal_*`, `started::*raw*`, `started::a_process_in_the_background_of_its_terminal_still_ends` |
| (reviews) | the state folder, secrets in Debug, the command of a program, dropped notices, base64, half pairs, signals by pid, errors of folders and files | `env::*`, `exec::every_program_gets_this_environment_alone`, `opening_line::a_notice_that_is_dropped_shows_nothing_more`, `js::base64_is_read_as_buffer_from_reads_it`, `session::*`, `paths::a_folder_or_file_that_cannot_be_made_says_which_step_failed` |
| (small shared functions, plan section 3) | checks without rules, login texts, store file, mcp names, secret references | `checks::*`, `login_texts::*`, `store_file::*`, `mcp_names::*`, `refs::*`. Not yet: `sshConnection`, `checkSshOptions`, `checkTunnel`, `kubeConnection` (they read words with the rules), `resolveProgram` (needs `local_folder`), `credentialRefs` (needs the secret sources) |
| test/secret-like.test.js | secretLike, secretStrength, targetWarnings, headerGroup; shownAddress, queryValues, addressHidden | `checks::secret_like::*`, `checks::headers::*`, `checks::address::a_piece_of_an_address_that_looks_like_a_secret_is_hidden` |
| (inventory tests of allow, block, review, names, ssh options, jumps, tunnels, clusters) | the checks of rules and connections | `checks::inventory::*`, `jumps::*` |
| test/audit.test.js | appendAudit writes one JSON line per call with ts, mode 0600; keeps a supplied ts; readAuditEntries skips lines that are not JSON objects | `audit::a_line_is_appended_with_its_time_and_read_back` |
| test/audit.test.js | appendAudit caps short, message, description and the older caps | answers (`clipEntry`) |
| test/audit.test.js | the log line: rows, ERROR, (invalid), without event, web code, verbose, placeholder time, upText | answers (`logFields`), `audit::a_line_shows_status_and_command` |
| test/audit.test.js | the log line: width, cuts, color of the printed line, the 10 wide target, escapes before cutting | of src/log-format.js, for the part that prints; `statusColor` and `logOptionsFor` are answers |
| test/audit.test.js | formatDuration; logOptionsFor follows the stream and the environment | answers |
| test/audit-rotate.test.js | the limits; under the limit; the UTC name; -2 and -3; five kept; -2 newer than the plain one; other names; a folder in the way; a missing file or folder | `audit::a_log_over_the_limit_is_renamed_and_five_are_kept` |
| test/audit-rotate.test.js | the default time and limit | not ported: Rust has no default arguments |
| test/audit-rotate.test.js | rotateAudit returns null when the file cannot be renamed | by the code (`.ok()?`); not tested, the tests may run as root |
| test/audit-rotate.test.js | old files (six tests) | `audit::the_logs_of_an_earlier_version_are_adopted` |
| test/audit-extra.test.js | long strings in args; refused with and without reason; (invalid); verbose brackets; no exit code or target; lifecycle placeholders | `audit::a_line_shows_status_and_command`, `audit::a_line_is_appended_with_its_time_and_read_back` |
| test/audit-extra.test.js | a width that is not a usable integer | the type: columns is a number or none; answers (`logOptionsFor`) |
| test/kind-contract.js, test/kinds-echo.test.js | the names, the tool, the sample; the echo kind through validate, decide, command and record | `stand_ins::echo_keeps_the_contract`, `stand_ins::echo_validates_decides_and_runs`, `traits::a_kind_is_found_and_counted`; the way through the whole core is for the program crate |
| test/command-kind.test.js | resolveProgram: an absolute path, a name on PATH, every refusal (the recorded answers hold folders of the recording and are not replayed) | `command::a_program_is_found_on_the_path_and_refused_for_every_reason` |
| test/private-files-protect.test.js | offLimits: a `file:` word, separators in names and in the state folder, very many parts, a trailing slash, a loop (the cases through the kinds are for their parts) | `file_limits::*` |
| test/private-files-protect.test.js | the cases of a Mac: the state folder under every name, behind the starts that are taken off a path, the folders above it (the cases through the kinds and the manifest of kubernetes are for their parts; the state folder written as a link in other letters needs the volume of a Mac) | `file_limits::the_cases_of_a_mac_of_the_javascript` |
| src/tools.js | the decision after a review | `traits::a_reviewed_call_keeps_the_words_and_the_prefix` |
| review of audit | a half line before an append; rotations of the same second; offsets of a time | `audit::a_line_after_a_half_line_is_read`, `audit::logs_rotated_at_the_same_second_do_not_replace_each_other`, `time::an_offset_is_read_as_node_reads_it` |

## Lines without a test

Measured with `-C instrument-coverage` over the tests of ksp-base, run as root and as another user. The tests of a module and `vendor/` are not counted.

| File | Why no test reaches the lines |
| --- | --- |
| started.rs | the signal handler and the ending of the list run in a helper process that a signal kills, so it writes no profile; the rest needs a pipe, a file of the list or a system call to fail |
| exec.rs | needs `ps` to be slow or to fail, a program that ends between the list and the signal, a wait that fails, or `ksproxy` that is ending, which would end every other test |
| local_folder.rs, file_roots.rs, file_limits.rs | a link or a folder that changes between two looks, a working folder that is gone, a machine without a home folder, a path of more steps than a test can make |
| resp.rs, http/matching.rs, http/tcp.rs, http/rule.rs | a connection that breaks inside a TLS stream (no TLS yet), a resolver that fails for a while, and branches that the reader before them already closes |
| audit.rs | a file system without hard links; a second rotation between two calls |
| allowlist/*, block_words.rs, shared.rs, json_place.rs, js.rs, js/path.rs, connection_string.rs, checks/headers.rs, checks/inventory.rs, refs.rs | branches that no input can reach, since the reader before them refuses it, or an error path of a call that was checked before |
| time.rs, session.rs | the C library that cannot tell a local time; another system than Linux |
| answers.rs, traits.rs | the text of a failed answer check; a count of a kind of its own, which the parts bring |
| review of file_limits | the path that a URL parser makes of a `file:` word | `file_limits::a_file_url_is_read_as_the_parser_of_node_reads_it` |
| the pilot of the next wave | a target without a folder | `local_folder::a_target_without_a_folder_has_a_folder_problem` |
| test/trust.test.js | the certificates of the extra CA files, their names and refusals, the lines, the bundle | `trust::certificates::tests::*` (the recorded answers, and certificates made by `tests/certificates/make.mjs` against `readExtraCas`; the file of `NODE_EXTRA_CA_CERTS` by `make-extra.mjs` against `tls.getCACertificates`); the cases with a test double of the tls module are not ported: Rust has no list of default CAs to set |
| test/trust.test.js | readLimitedFile: regular files, the limit, a named pipe, a device, the pipe of a process substitution (the case with a test double of fs is not ported) | `trust::only_a_regular_file_is_read_and_only_up_to_the_limit`, `trust::a_pipe_of_a_process_substitution_is_read_when_pipes_are_allowed` |
| test/credentials.test.js | credentialRefs and checkSource, against what Node does with 6000 entries made at random | `credentials::entries_are_taken_restored_and_renamed_as_node_does`, `credentials::one_reference_for_one_source`; the cases through validateInventory are for the part inventory |
| test/projects.test.js | projectFileNames, projectNames, isProjectFolder, projectFolders, liveSessions (the recorded answers hold folders of the recording) | `projects::*` |
| test/broker.test.js | callRefusal, answerBytes, callSocketOpen; the server and askCall are for the part wire | `broker::*` |
| src/checks.js | checkServiceUrl, plainHttpWarnings, the address findings | `checks::address::tests::*` (the recorded answers, and the URL of a service by hand), `tests/url_random.rs` (each against `src/checks.js` on addresses made at random) |
| test/rules-id.test.js, src/rules-id.js | the text that is hashed for the 40 recorded calls of rulesId; and the ids | `rules_id::the_hashed_text_is_that_of_node`, `rules_id::the_ids_are_those_of_node`, `rules_id::sha256_is_the_hash_of_the_standard` |
| test/terminal.test.js | the terminal itself is for the part secrets; ksp-base has its trait and a stand-in | `stand_ins::the_terminal_gives_its_answers_one_turn_at_a_time` |
| the run on macOS | recorded /tmp folders under the real /tmp | `answers::a_recorded_tmp_is_replayed_in_the_real_one` |
| the parts | lookedUpLogin: the memory, the value, the key alone, a stop | `password_login::a_login_is_looked_up_after_the_memory_and_before_a_stop` |
| the parts | a folder without permissions in the working folder is removed, a link is not followed | `command::a_folder_that_cannot_be_read_is_removed_with_the_working_folder` (says most as an ordinary user) |
