# The cases of the JavaScript tests of the part commands

Each `test('...')` of the JavaScript files, and the Rust test that covers it. The tests are in `tests/cli/`. "part NAME" says that the case is about code of another part, which covers it (its CASES.md). "waits: STEP" is a case of a later step of this part.

`the_recorded_answers_of_take_project` and `the_recorded_answers_of_hint_and_size` check the recorded answers. `command_lines_made_at_random_answer_as_node` replays `tests/random/cli.jsonl.gz`: 3,000 command lines made at random on made-up folders, with what Node 24 answered (streams, code, changed files with their modes); `tests/random/make.mjs` makes them again.

## test/cli.test.js

| Case | Covered by |
| --- | --- |
| --version prints the version | `help_no_arguments_and_the_version_print_to_stdout` |
| --help and no arguments print the usage | `help_no_arguments_and_the_version_print_to_stdout` |
| init writes a valid inventory once and never overwrites it | `init_writes_the_sample_once_and_never_overwrites_it` |
| an unknown command and an unknown start flag return 2 | `an_unknown_command_and_an_unknown_start_flag_are_usage_errors` |
| status with no session returns 1 | `status_says_that_there_is_no_session_and_how_to_start` |
| status lists each target and is 0 only when all are up | `status_lists_each_target_and_is_0_only_when_all_are_up` |
| log prints the last entries formatted, newest first, with the verbose detail | `log_prints_the_last_entries_newest_first_with_the_verbose_detail` |
| log --denied keeps only refused calls and --json prints raw lines | `log_prints_the_last_entries_newest_first_with_the_verbose_detail` |
| log skips unparseable lines and never prints raw control or bidi characters | `log_skips_broken_lines_and_never_prints_raw_control_or_bidi_characters` |
| log with no file says so and exits 0 | `log_with_no_file_says_so` |
| log rejects a bad -n or an unknown option with exit 2 | `log_arguments_are_validated` |
| the usage text lists log and start --verbose | `the_usage_and_the_usage_errors` |
| start accepts -v and --verbose as options | `v_and_verbose_are_options_of_start` |
| status shows the last call and the calls counted since the session started | `status_shows_the_last_call_and_counts_the_calls_since_the_session_started` |
| check reports allowed and refused commands without opening anything | `check_reports_an_inventory_problem_an_unknown_target_and_a_decision` |

## test/cli-inproc.test.js

| Case | Covered by |
| --- | --- |
| help, no arguments and the version print to stdout and succeed | `help_no_arguments_and_the_version_print_to_stdout` |
| an unknown command is a usage error | `an_unknown_command_and_an_unknown_start_flag_are_usage_errors` |
| init writes the sample inventory once and never overwrites it | `init_writes_the_sample_once_and_never_overwrites_it` |
| start arguments are parsed: unknown options and missing values are usage errors | `an_unknown_command_and_an_unknown_start_flag_are_usage_errors` |
| start arguments are handed to start: lists are merged, trimmed and checked against the inventory | `the_lists_of_a_flag_are_merged_and_trimmed`; the check against the inventory: part start |
| log arguments are validated | `log_arguments_are_validated` |
| log says so when there is no log, and otherwise shows the formatted entries | `log_with_no_file_says_so`, `log_prints_the_last_entries_newest_first_with_the_verbose_detail` |
| log skips a row that cannot be shown and prints the rows around it | `log_skips_a_row_that_cannot_be_shown_and_prints_the_rows_around_it` |
| status reports no session, then each target and the calls so far | `status_shows_the_last_call_and_counts_the_calls_since_the_session_started`, `status_lists_each_target_and_is_0_only_when_all_are_up` |
| status succeeds when everything is up | `status_lists_each_target_and_is_0_only_when_all_are_up` |
| check needs a kind, a name and a command | `check_needs_a_kind_a_name_and_a_command` |
| check reports an inventory problem, an unknown target, and a decision | `check_reports_an_inventory_problem_an_unknown_target_and_a_decision` |
| an error that is not an inventory error is not hidden by check | no Rust form: an environment holds only texts |
| mcp serves the protocol on the given input and output | `mcp_serves_the_protocol_on_the_given_input_and_output` |
| runCli stores the exit code of main | `run_with` gives the code of `main`: every test |
| runCli reports a failure of main on stderr and exits 1 | `init_leaves_a_folder_that_is_there_and_says_which_file_it_could_not_write` |
| runCli runs the real main with the process-like object | `run_with` is what every test calls |
| --web is no longer a flag of start: it is an unknown option like any other, and --view is the flag | `an_unknown_command_and_an_unknown_start_flag_are_usage_errors` |

## test/local-cli.test.js

| Case | Covered by |
| --- | --- |
| help lists --local and the flag of every kind for check | `the_usage_and_the_usage_errors` |
| start --local needs a list, and the list is handed to start and checked against the inventory | `the_lists_of_a_flag_are_merged_and_trimmed`; the check against the inventory: part start |
| check local says whether a command would be allowed | `check_local_says_whether_a_command_would_be_allowed` |
| an inventory that carries allowOutsidePaths is an error naming it, for check and for start | `check_refuses_an_inventory_that_the_kind_local_does_not_take`; `start`: part start: the run of `ksproxy start` |
| check local allows exactly the outside file a literal rule names | `check_local_allows_exactly_the_outside_file_that_a_literal_rule_names` |
| check local refuses the kubeconfig of any cluster in the inventory, by absolute path and through a link | `check_local_refuses_the_kubeconfig_of_any_cluster_also_through_a_link` |
| check local reports a folder that contains a kubeconfig of the inventory, as start does | `check_local_reports_the_folder_refusals_of_start` |
| check local reports the same folder refusals as start | `check_local_reports_the_folder_refusals_of_start` |
| check local refuses a local rule that does not start with the program name | `check_refuses_an_inventory_that_the_kind_local_does_not_take` |
| check local reports an unknown target, and an inventory that has no local section | `check_local_reports_an_unknown_target_and_an_inventory_without_local` |
| an inventory with "any" on a local target is an error for check and for start | `check_refuses_an_inventory_that_the_kind_local_does_not_take`; `start`: part start: the run of `ksproxy start` |
| status shows a loc row, up while the folder exists and down when it is gone | `status_shows_a_loc_row_up_while_the_folder_exists` |
| log shows a loc call in the standard shape | `log_shows_a_loc_call_in_the_standard_shape` |

## test/refused-status.test.js

| Case | Covered by |
| --- | --- |
| status shows the reason and exits 1 | `status_shows_the_reason_of_a_refused_target_from_the_closed_list_only` |
| a reason that is not in the closed list is not shown | `status_shows_the_reason_of_a_refused_target_from_the_closed_list_only` |
| an up record with a reason shows no reason and exits 0 | `status_shows_no_reason_for_a_target_that_is_up_or_whose_socket_is_closed` |
| a refused target among others shows its reason; all up exit 0 | `status_shows_no_reason_for_a_target_that_is_up_or_whose_socket_is_closed` |
| with the call socket closed the line is down and shows no reason | `status_shows_no_reason_for_a_target_that_is_up_or_whose_socket_is_closed` |
| a down record with a listed reason shows it when the call socket does not accept | `status_shows_the_reason_of_a_refused_target_from_the_closed_list_only` |

## test/golden.test.js

| Case | Covered by |
| --- | --- |
| golden: the tool definitions and the tools/list reply | part agent |
| golden: a valid inventory that uses every field of every kind | part inventory |
| golden: the message for each broken inventory | part inventory |
| golden: the agent notes for every variant of every kind | part agent |
| golden: the decision for a matrix of calls, with review on and off | part base |
| golden: the log line for every kind of entry, verbose and not, in the default format | part base |
| golden: the usage text, ksproxy check, ksproxy status and ksproxy list | `the_usage_and_the_usage_errors`, `check_answers_as_the_file_says`, `status_answers_as_the_file_says`, `list_answers_as_the_file_says`; the two `reconnect` sections: part start: the run of `ksproxy start` |
| golden: the request sent to the reviewer for one subject of each kind | part agent |

## test/list-command.test.js

| Case | Covered by |
| --- | --- |
| list shows the default, then each project by name, each by kind in the order of the kinds | `list_shows_the_default_then_each_project_by_name_each_by_kind` |
| list shows the names of the targets only, never a host, a description or a secret variable | `list_shows_the_names_of_the_targets_only` |
| list leaves out a default inventory that does not exist, without a message | `list_leaves_out_what_is_no_project` |
| list does not show projects/default.json as a second default, and skips names that are no project and files that are no json | `list_leaves_out_what_is_no_project` |
| list shows a project without a target as (no targets), and the default too | `list_shows_a_project_without_a_target_as_no_targets` |
| list --project shows that project only, in both spellings | `list_of_one_project` |
| list --project default shows the default inventory only | `list_of_one_project` |
| list takes the project flag before or after the kind | `list_of_one_project` |
| list --project refuses a list of projects, and a bad name, as the other commands do | `list_of_one_project` |
| list --project NAME with no such file says what loadInventory says, on stderr, with exit 1 | `list_of_a_project_without_a_good_file_says_what_the_inventory_says` |
| list --project default with no default inventory says what loadInventory says | `list_of_a_project_without_a_good_file_says_what_the_inventory_says` |
| list --project NAME with a broken file says the error, on stderr, with exit 1, and no kind line | `list_of_a_project_without_a_good_file_says_what_the_inventory_says` |
| list with no inventory file at all says to run init, with exit 1 | `list_with_no_inventory_file_says_to_run_init` |
| list with a projects entry that is a file counts as no project files | `list_says_it_when_the_projects_folder_cannot_be_read` |
| list says it when the projects folder cannot be read, and still lists the default | `list_says_it_when_the_projects_folder_cannot_be_read` |
| list with only an unreadable projects folder says that, and not that there is no inventory | `list_says_it_when_the_projects_folder_cannot_be_read` |
| list shows the good projects and one stderr line for each broken file, with exit 1 | `list_shows_the_good_projects_and_a_line_for_each_broken_file` |
| list shows a broken default inventory as one stderr line and still lists the projects | `list_shows_the_good_projects_and_a_line_for_each_broken_file` |
| list with a kind shows that kind only, by its friendly name or its short word | `list_with_a_kind_shows_that_kind_only` |
| list with a kind leaves out a project that has no target of it, even an empty one | `list_with_a_kind_shows_that_kind_only` |
| list with a kind that no project has says so, with the friendly name, and exit 0 | `list_with_a_kind_that_no_project_has_says_so` |
| list with a kind that no good project has, and a broken file, shows the error only | `list_with_a_kind_that_no_project_has_says_so` |
| list refuses an unknown kind, a second word and an unknown option as usage errors, with the usage text | `list_refuses_an_unknown_kind_a_second_word_and_an_option` |
| list writes no file and makes no session or state folder | `list_writes_no_file_and_makes_no_folder` |
| list ignores an inherited project name in the environment | `list_ignores_an_inherited_project_name` |
| the usage text has the list line after the status line, lined up | `the_usage_has_the_list_line_after_the_status_line` |
| takeProject tells no flag from default only when asked, and keeps its result as it was otherwise | `the_recorded_answers_of_take_project` |
| list names a folder called x.json in projects, and still lists the good project | `list_names_what_it_cannot_read_and_follows_a_link` |
| list shows a project file that is a link to a valid inventory file | `list_names_what_it_cannot_read_and_follows_a_link` |
| list names a project file it cannot read, and still lists the others | `list_names_what_it_cannot_read_and_follows_a_link` |

## test/log-format-cli.test.js

| Case | Covered by |
| --- | --- |
| log prints the columns of start with the width of the longest shown target, at least 10 | `log_prints_the_columns_of_start_with_the_width_of_the_longest_shown_target` |
| log with one short target uses the name column of 10 | `log_prints_the_columns_of_start_with_the_width_of_the_longest_shown_target` |
| log with a project names that project in the project field and gives the target as the name | `log_with_a_project_reads_its_folder_and_names_it` |
| log with a pattern prints only the fields of the pattern | `log_with_a_pattern_prints_only_its_fields` |
| log --log-format json gives the same bytes as --json, with a control sign and no project added | `log_format_json_gives_the_same_bytes_as_json` |
| log: --json and --log-format together, a flag without a value, twice, or a wrong pattern: exit 2, usage, nothing on stdout | `log_refuses_both_json_flags_a_missing_value_twice_and_a_wrong_pattern` |
| log -n counts only the rows that give a line, over rotated files | `log_n_counts_only_the_rows_that_give_a_line` |
| log: a refused call with a long made-up target does not widen the other lines | `a_long_made_up_target_of_a_refused_call_does_not_widen_the_other_lines` |
| log: an empty log file prints nothing, a row with odd values is skipped, and the width is read from the shown rows only | `an_empty_log_prints_nothing_and_the_width_is_read_from_the_shown_rows` |
| log cuts the lines at the width of a terminal and colours the status, read from the stream | `log_cuts_the_lines_at_the_width_of_a_terminal_and_colours_the_status` |
| log at 80 columns: a made-up target with a fake status inside keeps the real status at its place | `log_at_80_columns_keeps_the_real_status_beside_a_made_up_target` |
| log on a terminal: the id of the call first (8 characters of its callId), blank for an entry without one; a pipe has no id column | `log_on_a_terminal_has_the_id_of_the_call_first` |

## test/log-files.test.js

| Case | Covered by |
| --- | --- |
| log goes on into the rotated files, newest first, when -n asks for more than the current file has | `log_goes_on_into_the_rotated_files_when_n_asks_for_more` |
| log does not read a rotated file it does not need | `log_does_not_read_a_rotated_file_that_it_does_not_need` |
| log --denied and --json work across files | `log_denied_and_json_work_across_files` |
| log shows rotated files when the current file is missing, and says no log yet only when there is nothing | `log_denied_and_json_work_across_files` |
| log ignores a file in the logs folder with another name | `log_with_no_file_says_so` |
| status counts the calls of the session across a rotation | `status_counts_the_calls_of_the_session_across_a_rotation` |

## test/rules-cli.test.js

| Case | Covered by |
| --- | --- |
| loadInventory names the double backslash when a lone backslash before a star breaks the JSON | part inventory |
| loadInventory adds no hint for other JSON errors, nor for an escaped backslash before a star | part inventory |
| ksproxy check prints the regex rule that allowed a command, and warns first about a slow pattern | `check_prints_the_regex_rule_and_warns_first_about_a_slow_pattern` |
| ksproxy start warns about a slow pattern after the empty-allow warning and before the target is up | part start |

## test/review-cli.test.js

| Case | Covered by |
| --- | --- |
| check says a running session would ask the reviewer | `check_says_that_a_running_session_would_ask_the_reviewer` |
| check is unchanged for a listed command, a plain target, a write verb and a fixed refusal | `check_says_that_a_running_session_would_ask_the_reviewer` |
| check for a local target needs a listed program and plain arguments | `check_says_that_a_running_session_would_ask_the_reviewer` |
| check says why a refused command on a reviewed target would not reach the reviewer | `check_says_why_a_refused_command_would_not_reach_the_reviewer` |
| AGENT.md tells the agent which targets are reviewed | part agent |

## test/token.test.js

| Case | Covered by |
| --- | --- |
| the constants of the token and its folder, the same for every project | part wire |
| newToken makes ksp_ and 43 base64url characters, and keeps only its digest, with modes 0600 and 0700 | part wire |
| newToken without a project or with one writes the same file, and a new token replaces the old one | part wire |
| checkToken gives each of its six answers | part wire |
| a file that cannot be read, or that is not exactly a token record, never lets a token in | part wire |
| a root state folder that is a file makes the token unreadable, not absent | part wire |
| sameDigest compares two digests of any length without throwing | part wire |
| tokenState gives none, ok, revoked and expired with the record | part wire |
| noteUse writes the last use at most once a minute, in place, and never throws | part wire |
| noteUse writes unknown for an address that is not a short printable text | part wire |
| a revoke replaces the file, so a later note of use, which writes in the file it opened, cannot undo it | part wire |
| revokeToken: none, revoked, already | part wire |
| tokenLines for each state, never with the token | part wire |
| expiryWarning in the last 30 days only, and not for a revoked or expired token | part wire |
| ksproxy token prints the dates, never the token, and says when there is none | `token_prints_the_dates_never_the_token_and_says_when_there_is_none` |
| ksproxy token revoke: revoked, already, none, from any terminal | `token_revoke_says_revoked_already_and_none` |
| ksproxy token and token revoke with a file that cannot be read say so and exit 1 | `token_with_a_file_that_cannot_be_read_says_so` |
| any other word after token, and --project, is a usage error | `any_other_word_after_token_is_a_usage_error` |
| the usage lists the two token commands and the name default | `the_usage_lists_the_token_commands_and_the_name_default` |
| takeProject takes the name default as no project, and still refuses the flag twice | `take_project_takes_the_flag_in_both_spellings_and_leaves_the_other_words` |
| init --project default writes inventory.json, never projects/default.json | `project_default_works_without_an_old_project_of_that_name` |
| check --project default reads inventory.json, and is refused while projects/default.json exists | `an_old_project_named_default_makes_the_flag_a_usage_error` |
| status --project default is status without a project: every live session | `status_lists_the_default_first_then_each_live_project_by_name` |
| log --project default reads the default log folder, and is refused while p/default exists | `an_old_project_named_default_makes_the_flag_a_usage_error` |
| the other inventories still read projects/default.json, for its secret files and its ports, for every command | part inventory |
| a session folder p/default is never a project: the default session is listed once | part base |
| every write of token.json gives exactly TOKEN_FILE_BYTES bytes, and a note of use never changes the size | part wire |
| the largest record there can be fits in TOKEN_FILE_BYTES: times of 27 characters and 64 characters that JSON escapes | part wire |
| noteUse writes exactly the length of the file it read, and nothing when the record would not fit in it | part wire |
| revokeToken reads the file again just before its rename, and starts over when a new token came in between | part wire |
| revokeToken starts over when the file goes between its read and its rename, and then finds no token | part wire |
| revokeToken tries three times; the third revokes the record it read, so a token made after that read fails closed | part wire |

## test/listen-status.test.js

| Case | Covered by |
| --- | --- |
| status prints the listener, the token and each client after the sessions | `status_prints_the_listener_after_the_sessions`; the lines: part wire |
| status writes 1 wrong token for one and N wrong tokens for more | part wire |
| status says https when the listener uses TLS | part wire |
| status names each state of the token | part wire |
| status --project prints the same listener lines | `status_prints_the_listener_after_the_sessions` |
| status prints nothing of the listener for a dead pid, a bad file or a wrong shape | part wire |
| status cleans every text of the file before it is printed | part wire |
| readListener asks live whether the listener runs, with its pid and start time | part wire |
| readListener does not wait on a named pipe in the place of listen.json | part wire |
| status says what expose serves of each project, cleaned; counts of another shape are left out | part wire |

## test/unknown-kind.test.js

| Case | Covered by |
| --- | --- |
| a target of an unknown kind is in the state error, with or without a proxyPort | part agent |
| list_targets lists a target of an unknown kind with the state error | part agent |
| ksproxy status prints a target of an unknown kind with error and two dashes, and exits 1 | `status_prints_a_target_of_an_unknown_kind_with_error_and_two_dashes` |

## test/unique-names-cli.test.js

| Case | Covered by |
| --- | --- |
| ksproxy check shows the duplicate name and exits 2 | `check_shows_the_place_of_a_mistake_and_the_duplicate_name` |
| ksproxy start shows the duplicate name and exits 1 | part start: the run of `ksproxy start` |
| ksproxy list shows the project that has the duplicate name and still lists the others | `list_shows_the_duplicate_name_and_the_place_of_a_mistake` |
| ksproxy doctor shows the duplicate name | `a_name_that_two_kinds_use_is_the_inventory_line` |

## test/jumps-cli.test.js

| Case | Covered by |
| --- | --- |
| check allows a command that matches a rule and shows what would be sent | `check_shows_what_would_be_sent_to_a_target_with_jumps` |
| check on a target without jumps prints only the rule | `check_shows_what_would_be_sent_to_a_target_with_jumps` |
| check refuses a command that matches no rule | `check_shows_what_would_be_sent_to_a_target_with_jumps` |
| check refuses a word that starts with "=" | `check_shows_what_would_be_sent_to_a_target_with_jumps` |

## test/json-place-cli.test.js

| Case | Covered by |
| --- | --- |
| ksproxy list shows the place of the mistake, with and without --project, and no text of the file | `list_shows_the_duplicate_name_and_the_place_of_a_mistake` |
| ksproxy check shows the place of the mistake and no text of the file | `check_shows_the_place_of_a_mistake_and_the_duplicate_name` |
| ksproxy start shows the place of the mistake and no text of the file | part start: the run of `ksproxy start` |

## test/mcp-template.test.js

| Case | Covered by |
| --- | --- |
| mcp-template claude prints one line, for the default project, a project and every project | `mcp_template_claude_prints_one_line` |
| mcp-template json prints the mcpServers object, for the default project, a project and every project | `mcp_template_json_prints_the_object` |
| mcp-template quotes a word of the claude line for the shell, and not the JSON | `mcp_template_quotes_a_word_for_the_shell_and_not_in_the_json` |
| mcp-template checks the project as mcp does | `mcp_template_checks_the_project_and_the_agent` |
| mcp-template without an agent, with an unknown one or with a word too many is a usage error that names claude and json | `mcp_template_checks_the_project_and_the_agent` |

## test/examples-doc.test.js

| Case | Covered by |
| --- | --- |
| every kind has its page in docs/kinds, and there is no page for a kind that does not exist | `every_kind_has_its_page_and_no_page_names_a_kind_that_does_not_exist` |
| docs/EXAMPLES.md has a table of the kinds, in the order of the kinds, each with a link to its examples | `the_table_of_examples_has_the_kinds_in_order_each_with_a_link` |
| every kind page has one Examples section that opens with a read-only and a read-and-write example | `every_kind_page_has_one_examples_section_that_opens_with_a_read_only_and_a_read_and_write_example` |
| every example is one valid inventory entry of its kind, with a sample call allowed and one refused | `every_example_of_a_kind_page_gets_the_verdicts_of_the_page` |
| the examples of a kind have different names | `every_kind_page_has_one_examples_section_that_opens_with_a_read_only_and_a_read_and_write_example` |
| ${kind.key}, ${label}: ksproxy check decides each sample call as the page says | `every_example_of_a_kind_page_gets_the_verdicts_of_the_page` |

## test/agent-setup-doc.test.js

| Case | Covered by |
| --- | --- |
| ${heading}: the entry is valid and ksproxy check gives the verdicts of the page | `the_examples_of_the_setup_page_get_the_verdicts_of_the_page` |
| every doctor and start command uses real flags, takes values only after a flag and names the entries of the page | `every_doctor_and_start_command_of_the_setup_page_uses_real_flags_and_the_names_of_the_page` |
| the prompt keeps its rules of what the agent never does, and the rules section keeps the agent from start and doctor | `the_prompt_keeps_its_rules_and_the_rules_section_keeps_the_agent_from_start_and_doctor` |
| the prompt names pages that exist: the page of every kind, as the list of the inventory names it, and RULES.md | `the_prompt_names_pages_that_exist` |
| the prompt lists the kind words and the inventory lists exactly | `the_prompt_lists_the_kind_words_and_the_inventory_lists` |
| the table of every kind has one row for each kind, in order, with the real key and flag | `the_table_of_every_kind_has_the_real_key_flag_and_tunnel_of_each` |
| the tunnel column says yes exactly for the kinds that have a tunnel route, and its own for kubernetes | `the_table_of_every_kind_has_the_real_key_flag_and_tunnel_of_each` |
| the secret column names the secret fields of each kind | `the_secret_column_names_the_secret_fields_of_each_kind` |
| the word classes that item 2 of the prompt advises hold no dot and no slash | `the_setup_page_says_how_to_stop_the_session_and_what_a_kind_without_a_flag_has` |
| the prompt says that each kind without a flag has none | `the_setup_page_says_how_to_stop_the_session_and_what_a_kind_without_a_flag_has` |
| in each worked example the stop-the-session sentence comes before the first doctor line | `the_setup_page_says_how_to_stop_the_session_and_what_a_kind_without_a_flag_has` |
| the rules section names the three variables that move the folders | `the_prompt_keeps_its_rules_and_the_rules_section_keeps_the_agent_from_start_and_doctor` |

## test/protect-cli.test.js

| Case | Covered by |
| --- | --- |
| check refuses a protected path | `check_refuses_a_protected_path_and_a_secret_looking_name` |
| check refuses a secret-looking name | `check_refuses_a_protected_path_and_a_secret_looking_name` |
| check still allows an ordinary file | `check_refuses_a_protected_path_and_a_secret_looking_name` |
| AGENT.md carries the line once for each local target | part agent |

## test/projects-cli.test.js

| Case | Covered by |
| --- | --- |
| takeProject takes the flag in both spellings, anywhere, and leaves the other words | `take_project_takes_the_flag_in_both_spellings_and_leaves_the_other_words` |
| takeProject refuses a flag given twice, without a value, or with a bad name | `take_project_refuses_a_flag_twice_without_a_value_or_with_a_bad_name` |
| takeProject for check only looks before the kind | `take_project_for_check_only_looks_before_the_kind` |
| takeProject with allProjects takes --all-projects, anywhere, and leaves the other words | `take_project_with_all_projects` |
| takeProject with allProjects gives the result of before when the flag is not there, without the key allProjects | `take_project_with_all_projects` |
| takeProject refuses --all-projects with --project, in both orders and spellings, and given twice | `take_project_with_all_projects` |
| takeProject without allProjects refuses the flag, also beside --project and given twice | `take_project_with_all_projects` |
| takeProject for check refuses --all-projects before the kind and leaves it in the command after the kind | `take_project_with_all_projects` |
| an inherited project variable changes nothing in what takeProject gives for --all-projects | `take_project_with_all_projects` |
| --all-projects is a usage error for every command that does not take it, before anything is read | `all_projects_is_a_usage_error_for_every_command_that_does_not_take_it` |
| start and doctor with --all-projects: a wrong line of arguments is the usage error of several projects, before anything is read | `a_wrong_line_of_start_and_doctor_with_all_projects_is_a_usage_error_before_anything_is_read` |
| mcp --all-projects serves every running project, ends the process itself, and an inherited project chooses nothing | `mcp_serves_one_project_or_all_and_an_inherited_project_chooses_nothing` |
| mcp without the flag serves one project as before, and ends the process itself | `mcp_serves_one_project_or_all_and_an_inherited_project_chooses_nothing` |
| mcp refuses a word that starts with --all and is not the flag, with the flag or without it, and the flag beside --project | `mcp_refuses_a_near_miss_of_all_projects` |
| start and doctor with --all-projects and no inventory file say so, exit 1; an old projects/default.json is none | `start_and_doctor_with_all_projects_say_that_there_is_no_inventory` |
| start and doctor with --all-projects and a projects folder that cannot be read say so, exit 1, also with a default inventory | `start_and_doctor_with_all_projects_say_that_there_is_no_inventory` |
| check gives --all-projects after the kind to the rules of the target, unchanged | `check_reads_the_project_file_and_takes_a_flag_after_the_kind_as_a_word` |
| init --project writes the sample into the project folder and says how to start it | `init_of_a_project_writes_into_the_project_folder` |
| init without a project still writes inventory.json | `init_writes_the_sample_once_and_never_overwrites_it` |
| a bad project flag is a usage error with the rule, for every command, before anything is read | `a_bad_project_flag_is_a_usage_error_with_the_rule_before_anything_is_read` |
| both spellings of the flag give the same result for log | `log_with_a_project_reads_its_folder_and_names_it` |
| a missing project file names the file and the init command | `list_of_a_project_without_a_good_file_says_what_the_inventory_says` |
| start --project with no project file names the file and the init command of that project | part start: the run of `ksproxy start` |
| check --project reads the project file; a flag after the kind is part of the command | `check_reads_the_project_file_and_takes_a_flag_after_the_kind_as_a_word` |
| log --project reads that project\'s log folder only | `log_with_a_project_reads_its_folder_and_names_it` |
| status without a session says how to start, for the default and for a project | `status_says_that_there_is_no_session_and_how_to_start` |
| status lists the default first, then each live project in name order | `status_lists_the_default_first_then_each_live_project_by_name` |
| status with only projects live lists them without a default block | `status_lists_the_default_first_then_each_live_project_by_name` |
| status exits 1 when any listed target is not up, and shows each session\'s last call | `status_exits_1_when_any_target_is_not_up_and_shows_each_last_call` |
| status never follows a link under p, and a session file that is malformed or cannot be read is left out without stopping the list | `status_leaves_out_a_session_file_that_is_malformed_or_cannot_be_read` |
| status --project shows that project only, under its header line | `status_lists_the_default_first_then_each_live_project_by_name` |
| an inherited project variable never chooses a project, for any command or path through main | `an_inherited_project_variable_never_chooses_a_project` |
| the flag chooses the project even when the caller already has a different one in its environment | `an_inherited_project_variable_never_chooses_a_project` |
| an old project named default makes --project default a usage error, whichever file or folder it is | `an_old_project_named_default_makes_the_flag_a_usage_error` |
| the message names the file first when both an old file and an old folder exist | `an_old_project_named_default_makes_the_flag_a_usage_error` |
| --project default still works without an old project of that name | `project_default_works_without_an_old_project_of_that_name` |

## test/inventory-access-run.test.js

| Case | Covered by |
| --- | --- |
| start refuses a config folder that others can write: the folder, why and the fix, code 1, nothing opened | part start: the run of `ksproxy start` |
| a start that is not refused says the one WARN line, since the owner of the files can change them | part start: the run of `ksproxy start` |
| --all-projects checks every project file first and refuses the whole start, naming each bad file once | part start: the run of `ksproxy start` |
| start with a list of projects and with every project refuses the same way | part start: the run of `ksproxy start` |
| start with one project refuses a project file that others can write | part start: the run of `ksproxy start` |
| doctor says a FAIL line with the same text, opens no target, and gives 1 | `an_inventory_that_others_can_write_is_one_fail_line_and_no_target_is_opened` |
| doctor says the one WARN line when the owner can change the files, once for every project | `an_inventory_that_others_can_write_is_one_fail_line_and_no_target_is_opened` |
| portforward refuses before it reads an inventory or asks anything | `an_inventory_that_others_can_write_is_refused_before_anything_opens` |
| init makes a private folder and file, leaves a folder that is there as it is, and says which file it could not write | `init_leaves_a_folder_that_is_there_and_says_which_file_it_could_not_write` |
| init in a folder of root says that it needs sudo, and never advises sudo ksproxy | `init_in_a_folder_of_root_says_that_it_needs_sudo` |
| a known hosts file that others can write refuses start, doctor and a start of projects, before anything opens | part start: the run of `ksproxy start`; doctor and portforward: `a_known_hosts_file_that_others_can_write_is_refused_before_anything_opens`, `an_inventory_that_others_can_write_is_refused_before_anything_opens` |
| the same files that nobody else can write refuse nothing | part start: the run of `ksproxy start`; doctor and portforward: `a_known_hosts_file_that_others_can_write_is_refused_before_anything_opens`, `an_inventory_that_others_can_write_is_refused_before_anything_opens` |
| secrets and reconnect refuse an unsafe inventory with the same text, and list, check and mcp-template do not | `secrets_and_reconnect_refuse_an_inventory_that_others_can_write` |

## test/secrets-cli.test.js

| Case | Covered by |
| --- | --- |
| secrets with no store says so and calls no keychain | `with_no_store_it_says_so_and_calls_no_keychain` |
| secrets lists the names sorted, with a hint and the date, and never a whole value | `the_list_is_sorted_with_a_hint_and_the_date_and_no_whole_value` |
| secrets shows a damaged entry on stderr after the list and ends with 1 | `a_damaged_entry_is_told_after_the_list_and_ends_with_1` |
| secrets with only a damaged entry lists nothing but the damage | `a_damaged_entry_is_told_after_the_list_and_ends_with_1` |
| secrets set remembers a typed value, hidden, and makes the store | `set_remembers_a_typed_value_and_makes_the_store` |
| secrets set replaces an older value, for a name no inventory names | `set_remembers_a_typed_value_and_makes_the_store` |
| secrets set with an empty answer changes nothing and makes no store | `set_with_an_empty_answer_or_ctrl_c_changes_nothing` |
| secrets set with Ctrl-C ends with 1 and changes nothing | `set_with_an_empty_answer_or_ctrl_c_changes_nothing` |
| secrets set without a terminal ends with 1 and makes no store | `set_without_a_terminal_touches_nothing` |
| secrets set takes its terminal from the process when none is given | `set_takes_its_terminal_from_the_process` |
| secrets set refuses a malformed name with the rule text and the usage | `set_refuses_a_malformed_name_with_the_rule_and_the_usage` |
| secrets set shows the error text of a store that cannot take the value | `set_shows_the_error_of_a_store_that_cannot_take_the_value` |
| secrets forget removes the value, and says so when it is not there | `forget_removes_the_value_and_says_so_when_it_is_not_there` |
| secrets forget with no store says so and makes none | `forget_removes_the_value_and_says_so_when_it_is_not_there` |
| secrets forget shows the error text of a store that cannot be opened | `forget_removes_the_value_and_says_so_when_it_is_not_there` |
| a store that cannot be opened ends every form with its text and exit 1 | `a_store_that_cannot_be_opened_ends_every_form_with_its_text` |
| every other form is a usage error of the store without a project | `every_other_form_is_a_usage_error` |
| secrets forget refuses a word that is not a variable name, shows it nowhere and opens no store | `forget_refuses_a_word_that_is_no_variable_name_and_opens_no_store` |
| secrets set opens an existing store before it asks for the value | `set_opens_an_existing_store_before_it_asks_for_the_value` |
| secrets set with no store asks for the value first, then for the new passphrase twice | `set_opens_an_existing_store_before_it_asks_for_the_value` |
| secrets set without a terminal does not open an existing store | `set_without_a_terminal_touches_nothing` |
| secrets, set and forget give the keychain program no credential variable of any inventory file | `the_keychain_program_gets_no_credential_variable_of_any_inventory_file` |
| secrets prints the local day a value was remembered, in a zone far east and far west of UTC | `the_list_is_sorted_with_a_hint_and_the_date_and_no_whole_value`; the time zone: part base (`local_time_follows_the_time_zone`) |
| secrets set with a typed value longer than 64 KiB says so, ends with 1 and makes no store | `a_typed_value_over_64_kib_is_refused_and_makes_no_store` |
| secrets set with a value remembers it without asking, makes the store, and shows it nowhere | `set_with_a_value_remembers_it_without_asking` |
| secrets set with a value replaces an older value | `set_with_a_value_remembers_it_without_asking` |
| secrets set with a value keeps it exactly: dashes, --project, spaces, a line end, edge spaces | `set_keeps_a_given_value_exactly` |
| secrets set with an empty value says so, ends with 1 and does not touch the store | `set_with_an_empty_or_too_long_value_does_not_touch_the_store` |
| secrets set with a value of 64 KiB is kept and one byte more is refused, counted in bytes | `set_with_an_empty_or_too_long_value_does_not_touch_the_store` |
| secrets set with a value and a word more is the usage error and stores nothing | `set_with_a_word_more_is_the_usage_error_and_shows_no_word` |
| secrets set NAME --help or -h is the usage error: it stores nothing, asks nothing and opens no store or keychain | `set_help_is_the_usage_error_and_opens_nothing` |
| secrets set with a value and no terminal ends with 1 and does not touch the store | `set_without_a_terminal_touches_nothing` |
| secrets set with a value into a locked store shows the store\'s text and stores nothing | `set_into_a_locked_store_stores_nothing` |
| secrets set with a value into an existing store remembers it | `set_with_a_value_remembers_it_without_asking` |
| secrets set with a value gives it to no keychain program, in its arguments, its input or its environment | `a_given_value_goes_to_no_keychain_program` |
| secrets set with a value shows the error text of a store that cannot take it | `set_shows_the_error_of_a_store_that_cannot_take_the_value` |
| secrets set with a value never shows it for a bad name, swapped words when the value is no variable name, or a name such as PATH | `a_value_is_never_shown_for_a_bad_name` |
| secrets set NAME, with and without a value, gives the keychain program no variable of that name, even when no inventory names it | `set_gives_the_keychain_program_no_variable_of_the_name_it_sets` |
| secrets set of a name that is no secret name ends with the usage error and makes nothing | `a_name_that_is_no_secret_name_makes_nothing` |
| hintOf shows two characters and the last one from 12 characters on, and only *** below | `a_hint_shows_two_characters_and_the_last_one_from_twelve_on` |
| hintOf shows a character that is not a visible one as a question mark | `a_hint_shows_two_characters_and_the_last_one_from_twelve_on` |
| hintOf shows a sign that is drawn as nothing as a question mark | `a_hint_shows_two_characters_and_the_last_one_from_twelve_on` |
| the list shows no hint when stdout is no terminal, and the line of 0.15.0 is kept | `the_list_is_sorted_with_a_hint_and_the_date_and_no_whole_value` |
| hintOf counts code points: an emoji outside the basic plane is one character and is shown whole | `a_hint_shows_two_characters_and_the_last_one_from_twelve_on` |
| secrets lists a long value, a short one, one written by the vault as start does, and one of an older version, each with its hint | `the_list_shows_every_secret_with_its_hint_and_set_tells_it` |
| secrets set, typed and with a value, tells the hint, also for a short value, and keeps the rest of the value out of every output and file | `the_list_shows_every_secret_with_its_hint_and_set_tells_it` |
| secrets lists a login before the secrets, with its address and day, and no token | `the_list_shows_a_login_before_the_secrets_with_its_address_and_no_token` |
| secrets lists a login whose stored value cannot give an address without the address | `a_login_without_an_address_is_listed_without_one_and_another_type_is_passed_over` |
| secrets with only a login does not say that nothing is remembered | `the_list_shows_a_login_before_the_secrets_with_its_address_and_no_token` |
| secrets forget of a login tells the server with the refresh token, then forgets it | `forget_tells_the_server_with_the_refresh_token_then_forgets` |
| secrets forget of a login without a refresh token sends the access token | `forget_sends_the_access_token_without_a_refresh_token_and_no_client_id_without_one` |
| secrets forget of a login of no project, and a login that sends no client id | `forget_sends_the_access_token_without_a_refresh_token_and_no_client_id_without_one` |
| secrets forget removes the login whatever the revocation gave, and says why on stderr | `forget_removes_the_login_whatever_the_server_answered_and_says_why` |
| secrets forget does not follow a redirect and still forgets | `forget_removes_the_login_whatever_the_server_answered_and_says_why` |
| secrets forget of an unreachable server still forgets | `forget_removes_the_login_whatever_the_server_answered_and_says_why` |
| secrets forget sends nothing to an address that is not http or https, or to none | `forget_sends_nothing_to_an_address_that_is_no_web_address_or_to_none` |
| secrets forget of a damaged login or one of a wrong shape removes it and sends nothing | `forget_removes_a_damaged_login_and_one_of_a_wrong_shape_and_sends_nothing` |
| secrets forget of a login that is not there, and of one that is there for another name | `forget_of_a_login_that_is_not_there_says_so` |
| secrets forget of a word with a slash that is no login name says so, and a variable name keeps its text | `forget_of_a_word_with_a_slash_that_is_no_login_name_says_so` |
| secrets forget of a login shows the error of a store that cannot be opened, and sends nothing | `forget_shows_the_error_of_a_store_that_cannot_be_opened_and_sends_nothing` |
| secrets forget of a login that cannot be removed says so and keeps the login | `forget_of_a_login_that_cannot_be_removed_says_so` |
| secrets forget of a login takes over the lock of a dead process, leaves no lock, and leaves the client list alone | `forget_takes_over_the_lock_of_a_dead_process_and_leaves_the_rest` |
| secrets forget of a login with no lock leaves no lock file | `forget_reads_the_login_again_under_its_lock` |
| secrets forget of a login held by a live process waits, then forgets, and never removes that fresh lock | `forget_waits_for_the_lock_of_a_live_process_then_forgets_and_leaves_that_lock` |
| secrets forget of a login tells the server the token that is current after the lock | `forget_reads_the_login_again_under_its_lock` |
| secrets forget of a login that is gone or unreadable at the second read sends nothing | `forget_reads_the_login_again_under_its_lock` |
| secrets forget of a login prints no token anywhere | `forget_removes_the_login_whatever_the_server_answered_and_says_why` |
| secrets forget of a plain http revocation address uses it as it is | `forget_tells_the_server_with_the_refresh_token_then_forgets` |
| secrets forget and the list of logins work through main with the keychain stand-ins | `forget_and_the_list_of_logins_work_with_the_keychain` |
| secrets lists a login and a secret and passes over an item of another type | `a_login_without_an_address_is_listed_without_one_and_another_type_is_passed_over` |
| secrets forget of a login with an empty or unusable token sends nothing | `forget_removes_a_damaged_login_and_one_of_a_wrong_shape_and_sends_nothing` |

## test/secrets-from-file.test.js

| Case | Covered by |
| --- | --- |
| sizeOf is in B below 1 KiB, else in KiB with one decimal | `a_size_is_in_bytes_below_a_kib_and_else_in_kib_with_one_decimal` |
| set --from-file keeps the content as it is, its last line end and a byte order mark too | `from_file_keeps_the_content_as_it_is` |
| set --from-file takes 1 byte and 64 KiB, also of characters that the store escapes | `from_file_keeps_the_content_as_it_is` |
| set --from-file follows a link | `from_file_follows_a_link` |
| set --from-file refuses what is no file of 1 byte to 64 KiB of UTF-8 without NUL, and never shows its content | `from_file_refuses_what_is_no_file_of_text` |
| set --from-file refuses a named pipe without waiting, and a socket | `from_file_refuses_a_named_pipe_without_waiting_and_a_socket` |
| set --from-file names no path that it could not open: a secret may stand there | `from_file_names_no_path_that_it_could_not_open` |
| set --from-file names the path of a file it opened, with control characters escaped | `from_file_refuses_what_is_no_file_of_text` |
| set --from-file without a terminal reads nothing and makes no store | `set_without_a_terminal_touches_nothing` |
| set --from-file shows the error text of a store that cannot take it | `set_shows_the_error_of_a_store_that_cannot_take_the_value` |
| wrong forms of --from-file are usage errors: nothing is read, asked or stored | `wrong_forms_of_from_file_are_usage_errors` |
| secrets shows a value with a line break by its size, a single line by its hint, and neither in a pipe | `the_list_shows_a_value_with_a_line_break_by_its_size` |
| the usage text of ksproxy names --from-file | `the_usage_names_from_file` |
| an old field gets a value stored by --from-file without one final line end, and the store keeps the file | `an_old_field_gets_a_value_of_from_file_without_one_final_line_end` |
| a passwordEnv and a bearerEnv work with a token file that ends with a line end | `an_old_field_gets_a_value_of_from_file_without_one_final_line_end`; the bearer check: part http |
| an old field says that a stored line end alone is empty | `an_old_field_gets_a_value_of_from_file_without_one_final_line_end` |

## test/validate.test.js

| Case | Covered by |
| --- | --- |
| validate: every source of a target, a reviewer and a tunnel is checked, and no value, path or args shows | `every_source_is_checked_and_no_value_path_or_args_shows` |
| validate: a missing secret and a bad ssh password are FAIL lines; no file is read and no bash source is run | `a_missing_secret_and_a_bad_ssh_password_fail_and_no_file_is_read` |
| validate: old fields get a WARN with the new form, counted, and count as OK | `old_fields_get_a_warning_with_the_new_form_and_count_as_ok` |
| validate: an old field that fails is a FAIL line, one warning is one warning | `an_old_field_that_fails_is_a_fail_line` |
| validate: command and mcp variables, a tunnel, the port forwards and an entry with no credentials | `command_and_mcp_variables_a_tunnel_the_port_forwards_and_an_entry_without_credentials` |
| validate: a store that cannot be read fails the target, and one value is read once | `a_store_that_cannot_be_read_fails_the_target_and_one_value_is_read_once` |
| validate: an inventory that does not load, or that others can change, is one FAIL line | `an_inventory_that_does_not_load_or_that_others_can_change_is_one_fail_line` |
| validate: a file that the inventory names and that others can change is a FAIL of its project | `a_file_that_the_inventory_names_and_that_others_can_change_fails_its_project` |
| validate: --project, --all-projects, and no inventory file | `one_project_every_project_and_no_inventory` |
| validate: a usage error is 2 | `a_usage_error_is_2` |
| validate: a stop ends the checks | `a_stop_ends_the_checks_and_starts_no_other_project` |
| validate: without a host.vault it opens the store of the config folder and never makes one | `without_a_store_of_a_test_it_opens_the_store_of_this_machine_and_never_makes_one` |
| validate: a cluster with no tunnel, a tunnel key file, a plain user, a plain mcp variable and a reviewer without a key | `a_cluster_without_tunnel_a_tunnel_key_a_plain_user_and_a_reviewer_without_key` |
| validate: a stop between two projects starts no other one | `a_stop_ends_the_checks_and_starts_no_other_project` |
| init writes the sample in the new form, which loads with no old-field warning | `init_writes_the_sample_in_the_new_form` |
| validate: a whole file from a source is checked as its source, never as a path | `a_whole_file_from_a_source_is_checked_as_its_source` |
| validate: a value that start refuses before it connects is a FAIL line, without the value | `a_value_that_start_refuses_before_it_connects_is_a_fail_line_without_the_value` |
| validate: a closed output ends it without a trace | `a_closed_output_ends_it_without_a_trace` |
| validate: no bash source and no command of secrets is run; without bash on PATH a bash source fails | `no_bash_source_and_no_command_is_run_and_without_bash_a_bash_source_fails` |
| validate: an old name with a command is not run when another of its target fails | `an_old_name_with_a_command_is_not_run_when_another_of_its_target_fails` |
| validate: values that the kinds take are OK, and a bad secret header of a remote mcp server is a FAIL | `values_that_the_kinds_take_are_ok_and_a_bad_header_of_an_mcp_server_fails` |
| validate: one bash line for the user and the password is the FAIL of start | `one_bash_line_or_variable_for_user_and_password_is_the_fail_of_start` |
| validate: a value that a kind refuses is named with its key | `a_value_that_a_kind_refuses_is_named_with_its_key` |
| validate: an old field and credentials with one variable for user and password is the FAIL of start | `one_bash_line_or_variable_for_user_and_password_is_the_fail_of_start` |

## test/doctor.test.js

| Case | Covered by |
| --- | --- |
| the state folder of a run can be moved: what is built on it follows, the root and config folders do not, no child sees it | part base: `a_state_folder_of_a_run_moves_the_session_only` (`paths.rs`) |
| the log line shows OK in green and FAIL in red, with two dashes for a check that is not a target | part wire: the recorded answers of the log line |
| doctor with no selection checks every target, each in a temporary folder that goes, and writes nothing of a session | `with_no_selection_every_target_is_checked_and_nothing_of_a_session_is_written` |
| every argument form of start selects in doctor the targets that start opens | `every_argument_form_of_start_selects_the_targets_that_start_opens` |
| every pre-check of start fails, one run reports them all, and the targets it can reach are still checked | `every_pre_check_of_start_fails_in_one_run_and_the_targets_it_can_reach_are_checked` |
| a running session of one project: that project fails and opens nothing, the other one is checked | `every_pre_check_of_start_fails_in_one_run_and_the_targets_it_can_reach_are_checked` |
| --all-projects checks the default and every project by name, each line with its project, whatever project the environment names | `all_projects_checks_the_default_and_every_project_whatever_the_environment_names` |
| --all-projects: a running project is SKIPPED, no failure, and nothing of it is loaded; one project left still names each line PROJECT/TARGET | `all_projects_skips_a_running_project_and_loads_nothing_of_it` |
| --all-projects with one project file only: each line of it still names its project | `all_projects_with_one_project_file_still_names_the_project_in_each_line` |
| --all-projects with every project running: one line that says so, exit 0, and nothing is checked | `all_projects_with_every_project_running_says_so_and_checks_nothing` |
| target names: one name means one target, names with a kind flag, an unknown name, and names with several projects | `target_names_select_one_target_each_and_an_unknown_one_opens_nothing` |
| a target that cannot open: the SKIPPED line of start, then FAIL, and the next targets are still checked | `a_target_that_cannot_open_has_the_skipped_line_of_start_and_fail_and_the_next_are_checked` |
| the doctor check of a kind: its detail, a failure, a throw, no result, the time limit, and no secret in any line | `the_check_of_a_kind_gives_its_line_within_its_limit_and_no_line_shows_a_secret` |
| Ctrl-C while a check runs: that target is closed, nothing more opens, the temporary folder goes, exit 1 | `ctrl_c_while_a_check_runs_closes_the_target_and_opens_nothing_more` |
| Ctrl-C while a target opens: it is closed once open gives its result, and no check runs | `ctrl_c_while_a_target_opens_closes_it_once_open_ends_and_runs_no_check` |
| the other ways to stop: a signal before any target, a fatal error, a closed output | `a_signal_and_a_closed_output_stop_the_run` |
| the socket paths: a path of start over its limit is reported, and one of the temporary folder stops that project | `a_socket_path_of_start_over_its_limit_is_reported_and_one_of_the_temporary_folder_stops_the_project` |
| the command line: start\'s usage errors, exit 2, and the doctor line of the usage | `the_usage_errors_are_those_of_start_with_the_name_of_doctor` |
| a kind without a doctor check is OK once its target opens | `a_kind_without_a_doctor_check_is_ok_once_its_target_opens` |
| with several projects every line of doctor has the columns of the log, as wide as the longest name of all projects, and no [NAME] | `with_several_projects_every_line_has_the_columns_of_the_log_as_wide_as_the_longest_name` |
| names have no upper width: two projects that start alike, each with a long target, stay whole in one column | `names_have_no_upper_width` |
| a project that runs is SKIPPED first and its name counts for the width | `a_project_that_runs_is_skipped_first_and_its_name_counts_for_the_width` |
| the targets of a project that already runs do not widen the columns | `the_targets_of_a_project_that_runs_do_not_widen_the_columns` |
| a project without a target, one with a wrong inventory and one with a target named inventory: each line has its own name, and the exit code is 1 | `each_line_has_its_own_name_with_an_empty_project_a_wrong_one_and_a_target_named_inventory` |
| with one project the lines have the same columns, the width comes from its targets, and nothing is put in front of them | `with_one_project_the_width_comes_from_its_targets_and_nothing_is_in_front_of_them` |
| doctor never cuts a line to the terminal, and colours the status of every line with several projects, on a terminal | `no_line_is_cut_to_the_terminal_and_the_status_has_its_colour` |
| the secrets of a project are hidden in each of its lines, with several projects too | `the_secrets_of_a_project_are_hidden_in_each_of_its_lines_with_several_projects` |

## test/ssh-password-start.test.js, the helper of doctor

| Case | Covered by |
| --- | --- |
| doctor: a helper that cannot start is a FAIL line of that project, not the end of the run | `a_helper_that_cannot_start_is_a_fail_line_of_its_project_and_the_next_is_checked` |

## test/trust-doctor.test.js

| Case | Covered by |
| --- | --- |
| doctor trusts the files of every project and of the flag once, says so in one line, then checks the targets | `the_extra_cas_of_every_project_and_of_the_flag_are_said_in_one_line` |
| a system store that cannot be read is the FAIL line of the extra CAs, and then no target is checked | `a_store_of_the_system_that_cannot_be_read_fails_the_line_of_the_extra_cas_and_nothing_is_checked`; the text: part base (`trust.rs`) |
| a bad extra CA file is a FAIL line of doctor, and then no target is checked | `a_bad_extra_ca_file_fails_its_line_and_no_target_is_checked` |
| an expired extra CA makes the extra CAs line FAIL, still named expired, while the CAs are set and every target is still checked | `an_expired_extra_ca_fails_its_line_and_every_target_is_still_checked`; its second run, a CA that only expires soon: `a_ca_that_only_expires_within_30_days_is_ok_with_its_warning` |
| doctor protects a file of --extra-ca-file from local targets, as start does | `a_file_of_the_flag_is_protected_from_local_targets_and_without_files_there_is_no_line` |
| without the key and the flag, doctor prints no extra CAs line and never touches the tls module | `a_file_of_the_flag_is_protected_from_local_targets_and_without_files_there_is_no_line` |
| doctor with the real tls module adds the certificates to the default CAs of the process | part base: adding the CAs to the TLS of the process (`http/tls`) |

## test/trust-cli.test.js

| Case | Covered by |
| --- | --- |
| --extra-ca-file without a path, or with one that is neither absolute nor after ~/, is a usage error of start and doctor | `the_usage_errors_are_those_of_start_with_the_name_of_doctor`; start: part start: the run of `ksproxy start` |
| log and check still refuse --extra-ca-file, as any flag they do not know | `log_and_check_refuse_extra_ca_file_as_any_flag_they_do_not_know` |
| the usage names --extra-ca-file on the start lines, which doctor and the listener take as start ... | `the_usage_and_the_usage_errors` |
| start takes --extra-ca-file once, many times and in the = form, ~/ included, after the files of the inventory | `start_takes_the_flag_in_every_form_after_the_files_of_the_inventory_and_each_file_once`, `start_takes_the_flag_alone_once`, `start_sets_the_cas_of_the_flag_after_those_of_the_inventory_in_the_order_named` |
| without the key and the flag, start never touches the tls module and says nothing of it | part start |

## test/identity-file-protect.test.js

| Case | Covered by |
| --- | --- |
| secretFiles of the ssh and Kubernetes kinds give the key files; routeKeyFiles gives those of the service tunnels | part inventory (its CASES.md) |
| knownHostsFiles: the absolute UserKnownHostsFile of options, ~/ expanded, never one with % or a relative one | part inventory (its CASES.md) |
| the UserKnownHostsFile of options is kept from local targets in the four places | part inventory (its CASES.md) |
| UserKnownHostsFile=/dev/null breaks nothing: the ssh target and a local target both open | part start: opening targets |
| otherSecretFiles takes identityFile of ssh entries and tunnel.identityFile of every kind in the other files | part inventory (its CASES.md) |
| ksproxy check refuses a local folder that holds the key of an ssh target, a Kubernetes tunnel, a service tunnel, or another file | `check_refuses_a_local_folder_that_holds_the_key_of_a_target` |
| start skips and doctor fails a local target whose folder holds the key, with the text of a kubeconfig | `a_local_target_that_holds_a_key_file_of_an_ssh_target_fails`; start: part start |

## test/doctor-leftovers.test.js

| Case | Covered by |
| --- | --- |
| a doctor killed with SIGKILL leaves its short folder, its proxy and its ssh master: the next doctor stops them and removes the folder | `the_next_doctor_stops_what_a_killed_doctor_left_and_removes_its_folder` (ksproxy/tests/commands_leftovers.rs); the folder and its record: part inventory (its CASES.md) |
| the next doctor stops what a killed doctor of an older version left, with the line of its own clean-up | `the_next_doctor_stops_what_a_killed_doctor_of_an_older_version_left` (ksproxy/tests/commands_leftovers.rs) |
| the next start stops what a killed doctor of an older version left, one without a list of its programs, with the line of its own clean-up, removes the folder, and opens the cluster on that port | `the_next_start_stops_what_a_killed_doctor_of_an_older_version_left_and_opens_the_cluster` (ksproxy/tests/commands_leftovers.rs) |
| a doctor folder is cleaned only when its owner record names a process that is gone, and a folder that resists is left | part inventory (its CASES.md) |
| two clean-ups at once, as the starts of several projects run them: the first takes the folder over, the second leaves it | part inventory (its CASES.md) |
| the clean-up of leftovers leaves the folder vault of the store and its files alone | part inventory (its CASES.md) |

## test/portforward-cli.test.js

| Case | Covered by |
| --- | --- |
| the arguments: names or --all, names with one project only, and every option of start refused with its own text | `the_recorded_answers_of_the_arguments` |
| through main: a usage error is exit 2 with the usage, and the input must be a terminal, also with names or --all | `a_usage_error_is_2_with_the_usage_and_the_input_must_be_a_terminal` |
| --all opens each port of the four forms: the rows show name and description only, the log has each open and close, and nothing reaches the agent | `all_opens_each_port_for_yourself_logs_each_open_and_close_and_leaves_nothing`; the four forms and what answers through them: part start |
| names: only those open; an unknown name, or one without localPort, stops before anything opens, with the texts of start | `names_open_only_those_and_a_wrong_name_stops_before_anything_opens` |
| the picker asks, as start does, with only the ports for yourself; nothing picked, or a picker that was left, opens nothing | `the_picker_asks_with_the_ports_for_yourself_and_nothing_picked_opens_nothing`; the picker on a terminal: part start |
| several projects: --all-projects leaves out one without ports; a list stops at it; names of the rows carry the project | `several_projects_name_the_rows_and_one_without_ports_is_left_out_or_stops` |
| beside a running start of the same project: a port that the start holds is SKIPPED before its route opens; the start and its agent see no change | `a_port_that_something_holds_or_another_project_names_is_skipped`; beside a start: `beside_a_start_a_port_that_the_start_holds_is_skipped_and_the_start_sees_no_change` (ksproxy/tests/commands_portforward.rs) |
| two at once: each its own folder and its own routes; a port that the other holds is SKIPPED; a port of another project too | `a_port_that_something_holds_or_another_project_names_is_skipped` |
| a route that stops answering is DOWN, says to run again, and UP once it answers; a tunnel port that is taken is SKIPPED | `a_route_that_stops_answering_is_down_and_up_again_once_it_answers`; the taken tunnel port: part kube |
| what a killed run left, its proxy and its ssh connection, the next run cleans up, and then opens the same port | `what_a_killed_run_left_the_next_run_cleans_up_and_opens_the_same_port` (ksproxy/tests/commands_portforward.rs) |
| an error that nothing caught ends the run as a stop does, with exit code 1, and leaves nothing | no Rust form: a panic is DIFFERENCES.md (A fault of the program itself) |
| Ctrl-C while a route opens: it ends at once with 0, says CLOSING, opens no other project, and leaves nothing | `ctrl_c_while_a_route_opens_ends_at_once_with_0_and_opens_no_other_project` |
| an output that closes stops the run with 0; a socket path that is too long stops it before anything opens | `an_output_that_is_closed_stops_the_run_with_0`, `a_socket_path_that_is_too_long_stops_before_anything_opens` |
| two processes that append to one access log at once lose no line and break none | part base: `append_audit` |

## test/portforward-projects.test.js

| Case | Covered by |
| --- | --- |
| the files of the new servers and clusters of the port forwards of every other file are kept from local targets, used or not, also where the file is not valid | part inventory (its CASES.md) |
| the localPort and the tunnel port of the port forwards of another file are used ports (those of a live session: test/projects-ports.test.js) | part inventory (its CASES.md) |
| ksproxy check warns about each port forward that no target uses and that has no localPort, and decides as before | `check_says_the_warnings_of_the_port_forwards` |

## test/portforward-start.test.js

| Case | Covered by |
| --- | --- |
| two postgres targets through one ssh entry open through one shared connection; a call gets the host of "to" and a loopback port | part start |
| a certificate that does not verify: the way out names the "to" of the portforward, not a "host" that the target does not have, at start and in doctor | part start |

## test/expose-command.test.js

| Case | Covered by |
| --- | --- |
| expose: what it needs, and each word that cannot be read, before anything listens | `what_expose_needs_and_each_word_that_cannot_be_read_before_anything_listens` |
| expose: an inventory that does not load, no inventory at all, nothing to serve, an old project named default | `an_inventory_that_does_not_load_no_inventory_nothing_to_serve_and_an_old_project_named_default` |
| a list: the lines of the preview, the counts, the log rows, calls through the running start, and Ctrl-C | `a_list_gives_the_preview_the_counts_and_the_log_rows_and_ends_at_ctrl_c`; calls through a running start: `calls_reach_a_start_that_begins_later_and_its_terminal_shows_the_exposure` (ksproxy/tests/commands_expose.rs) |
| --all-projects --all: every project with a target; a project without one is not served, and a start that begins later is | `all_projects_all_serves_each_project_with_a_target`; a start that begins later: the same test of ksproxy/tests/commands_expose.rs |
| a token that is there: its dates and the addresses; --new-token and a typed new-token; without a terminal no token | `a_token_that_is_there_shows_its_dates_and_without_a_terminal_none_is_made` |
| a port that is taken, a second expose, and a log that cannot be written | `a_port_that_is_taken_a_second_expose_and_a_log_that_cannot_be_written` |
| a closed output and a crash end it with 1, and the program of a call that runs does not stay | `a_closed_output_ends_it_with_1`, `a_closed_standard_error_ends_it_with_1`, `a_closed_standard_error_ends_it_with_1_at_the_log_rows_too` (expose_more.rs), `a_pipe_that_is_closed_ends_it_with_1`, `each_signal_ends_it_with_0_and_nothing_stays`, the program of a call too (expose_process.rs); a panic: `a_panic_that_nothing_catches_ends_it_with_1` (src/expose_cli.rs), DIFFERENCES.md; with a running start: `the_program_of_a_call_ends_with_expose_and_a_running_call_with_its_start` (ksproxy/tests/commands_expose.rs) |
| TLS: https, and the key file of expose refused to every local target while it runs, a local agent too | `the_key_file_of_expose_is_refused_to_every_local_target_while_it_runs` (ksproxy/tests/commands_expose.rs) |
| a brokered call inside start keeps the key file of a listener that runs, and no longer once it is gone | part agent: the tools read `listen_status::key_file` |
| --all-projects --all: tools/list is that of ksproxy mcp, whatever the inventory file says by now | `tools_list_of_all_projects_all_stays_that_of_mcp_whatever_the_file_says_by_now` |
| each check before it listens: the first failure is printed, exit 1, and the running token stays as it is | `each_check_before_it_listens_is_the_one_line_and_the_token_stays_as_it_is` |
| a token that cannot be made once it listens: the listener is closed again, exit 1 | `a_token_that_cannot_be_made_once_it_listens_closes_the_listener_again` |
| the expiry warning: at the start and on each tick of host.limits.warnMs | `a_token_that_expires_soon_is_said_at_the_start_and_on_each_tick` |
| expose: the flags of start that are not enough, or that do not go together | `the_flags_of_start_that_are_not_enough_or_that_do_not_go_together` |
| expose: a target or a project that does not exist is said as start says it | `a_target_or_a_project_that_does_not_exist_is_said_as_start_says_it` |
| expose with the flags of start: what each line serves, and nothing of the rest | `the_flags_of_start_serve_what_they_name_and_nothing_of_the_rest` |
| expose --all and a kind flag without --project serve inventory.json beside an old project named default | `an_old_project_named_default_changes_nothing_for_a_line_that_does_not_say_default` |
| expose --project a,b --all leaves out the projects without a target, and says so only when none is left | `projects_without_a_target_are_left_out_and_said_only_when_none_is_left` |

`lines_of_expose_made_at_random_do_as_node` (expose_random.rs) replays `tests/random/expose.jsonl.gz`: 3,000 lines on made-up folders with what Node 24 did (streams, code, changed files, and what an expose that listens answers to a few messages); `tests/random/expose.mjs` makes them again. `expose_more.rs` has the calls of the network that a made-up session carries out.


## test/listen-origin.test.js

| Case | Covered by |
| --- | --- |
| entries written for a call with an origin carry from and client; without one they are as before | part agent |
| start copies a valid origin into its entry and drops an invalid one, and the call still runs | part start |
| the call socket request carries origin only when given, and a server accepts it with or without | part wire |
| the log line shows from after the target, and leaves a line without from as it was | part wire: the log line |
| log --from keeps only the entries of that address, with --denied, --json and -n | `log_shows_the_rule_of_a_call_from_the_rules_history_and_only_the_entries_of_from`, `log_denied_and_json_work_across_files` |

## test/start-no-listen.test.js

| Case | Covered by |
| --- | --- |
| ${command} with options of the listener ends with exit code 1 and one line that serves the same projects with every one of them | `options_of_the_listener_end_with_1_and_one_line_that_serves_the_same_with_every_one_of_them` |
| ${command}: the line names the projects of --project wherever it stands, and --all with --all-projects only | `the_line_names_the_projects_of_the_line_and_all_with_all_projects_only` |
| a --project without a value or with a wrong name is the usage error as before | `a_wrong_project_is_the_usage_error_as_before_and_portforward_knows_no_option_of_the_listener` |
| portforward knows no option of the listener | `a_wrong_project_is_the_usage_error_as_before_and_portforward_knows_no_option_of_the_listener` |
| the usage names the listener for expose only | `the_usage_names_the_listener_for_expose_only` |

## The usage cases of `start` in test files of other parts

| Case | Covered by |
| --- | --- |
| start-interactive-cli: --interactive with --log-format is a usage error, and so is a start without a terminal or with TERM=dumb; -i is the short form | `interactive_needs_a_terminal_on_input_and_error_and_takes_no_log_format` |
| start-web: --view needs a terminal on standard error, and is an unknown option anywhere else | `view_needs_a_terminal_on_standard_error` |

## The halves of other test files whose `start` cases are in ksp-start (`tests/cli/kinds.rs`)

| JavaScript case | Covered by |
| --- | --- |
| call-start: the log line shows a call_start as STARTED; `ksproxy log` shows one only when no call of its callId was read, with --denied, --from, --json, -n; a direct and a brokered call that have not ended show STARTED in `ksproxy log` | `log_shows_a_call_start_only_when_no_call_of_its_id_was_read_and_every_flag_works_on_it` |
| call-start: `ksproxy log` pairs a call_start in a rotated file with its end | `log_pairs_a_call_start_in_a_rotated_file_with_its_end_in_a_newer_one` |
| call-start: `ksproxy status` counts the calls and no call_start | `status_counts_the_calls_of_the_session_and_no_call_start` |
| broker-start: status shows a brokered target down when the call socket is gone | `status_shows_a_brokered_target_down_when_the_call_socket_is_gone` |
| projects-hints: check with --project after the kind | `check_with_project_after_the_kind_says_where_the_flag_goes_in_both_spellings` |
| projects-secrets: the `check` halves (another inventory file, one that cannot be read, extra CA files) | `check_refuses_a_local_folder_that_holds_a_file_another_inventory_file_names`, `check_refuses_every_local_target_while_another_inventory_file_cannot_be_read`, `check_refuses_a_local_folder_that_holds_an_extra_ca_file_of_this_inventory_or_of_another` |
| kube-from-file: the three `check` cases | `check_kube_decides_from_file_...`, `the_two_inputs_of_the_review_are_refused_by_check_with_allow_any`, `check_kube_allows_a_file_under_a_root_named_kube_...` |
| mcp-start: check with the kind word mcp; the `check` half of block; of plain http | `check_takes_the_kind_word_mcp_...`, `check_says_which_block_rule_refuses_an_mcp_call_...`, `check_of_a_remote_server_over_plain_http_...` (a `1e999` is refused one check earlier, DIFFERENCES.md) |
| mcp-start: doctor of a local server | `doctor_of_a_local_server_lists_its_tools_...` |
| mcp-oauth-start: the two doctor cases | `doctor_finds_a_remembered_login_ok_...`, `doctor_fails_a_renewal_that_fails_...` |
| mcp-wide: what check, secrets and doctor print | `check_secrets_and_doctor_show_no_secret_header_or_token_of_a_remote_server` |
| mcp-direct: the listener half of "each project lists and routes only its own tools" | `each_project_lists_and_routes_only_its_own_tools_through_the_listener` (through `expose`) |
| redis-tunnel, http-tunnel: `ksproxy doctor` on tunnelled targets | `doctor_on_a_tunnelled_redis_target_...`, `doctor_on_a_tunnelled_target_of_each_http_kind_passes` |
| start-sources: the two doctor cases of the store (Linux only: a passphrase store) | `passphrase::doctor_uses_a_remembered_value_...`, `passphrase::without_a_terminal_a_passphrase_store_is_locked_...` |
| start-sources: doctor of one project and the credential variables of another | `doctor.rs`: `the_command_and_the_store_get_no_credential_variable_and_what_they_give_is_hidden` |
| kind-live: check by the key; no argument reads as a flag; the usage | `check_finds_a_target_of_a_kind_without_a_flag_...`, `the_usage_shows_no_flag_for_a_kind_without_one_...` |
| rules-history-start: what `log` shows of a call, with and without the history | `log_shows_the_text_of_a_rule_from_the_history_...` |

`tests/cli/kinds.rs` needs the example `mcp_doctor_stand_in` (a link to the stand-in of ksp-mcpkind): the tests of the package build it, a run of the one test target does not.

## Lines without a test

Line coverage of `src/` with rustup's llvm-tools is 96% (`-C instrument-coverage`). Each line that no test runs is one of these:

| Lines | Why |
| --- | --- |
| `lib.rs` `run`; `cli/serve.rs` standard input and output of `mcp` | they take the streams of the process: the program, `mcp_speaks_on_standard_input_and_output_and_says_the_rest_on_standard_error` (ksproxy/tests/commands_program.rs) |
| `cli/serve.rs` the loader and the lines that `mcp` says on standard error | they run at a `tools/list` of an inventory and at a call that says something: the same test of commands_program.rs, and the part agent |
| `doctor.rs` and `portforward_cli.rs`: the logins with a saved password, their lines, the close of the helper and its failure | the ssh helper runs the program file: `a_saved_ssh_password_is_given_to_ssh_by_the_program_itself` (commands_program.rs), `a_saved_ssh_password_of_a_port_is_given_to_ssh_by_the_program_itself` (commands_portforward.rs) |
| `doctor.rs`, `portforward_cli.rs`: a stop between two steps of an open, a stop of a forward that is being tried | it has to come between two awaits that no test can hold |
| `doctor.rs`: the version of a new cluster of the port forwards, the lines of a clean-up of leftovers | they need a kubectl that runs and processes that a killed run left: commands_leftovers.rs, and the parts kube and inventory |
| `doctor.rs`, `portforward_cli.rs`, `expose_cli.rs`, `validate.rs`: an error of `load_project` that is none of the inventory, an unreadable projects folder after the checks | a failure of the system between two reads of the same files |
| `expose_cli.rs`, `portforward_cli.rs`, `doctor.rs`, `validate.rs`: SIGWINCH, SIGCONT, a hang-up of `validate`, the channel of signals closed or behind | these signals change nothing; the arm is empty |
| the fall-backs to the signals and the keychain of this machine when the host gives none | a test must not take them: the program; its signals in the commands_*.rs tests, the keychain of the machine in none |
| `cli/files.rs` an error of `init` that is no refusal to write; `cli/show.rs` a session that is no object; `secrets_cli.rs` a date that cannot be shown; `validate.rs` a bash path with a byte 0, a refused value that names no item, a format without a field; `cli/args.rs` the text of a `--log-format` without a value in a place that the caller never reaches | guards of states that the code before them does not let through |

## Planted faults

Faults were put into `src/` one at a time, and the tests of the crate run for each. Where a person or an agent would
notice the fault, a test fails on it now. These no test sees, and nobody would notice them:

| Fault | Why nobody notices |
| --- | --- |
| a close left out: the ports of `portforward`, the private files and the stop of the check of `doctor`, the listener of a refused `expose` | the value that is dropped closes it too: the port refuses, the file and the folder are gone |
| the reason of the end of `portforward` not passed through `hide_route` | every reason is a fixed text |
| `-i`: the lines of ssh not given back, the screen not closed | `start` closes the screen itself, and the process ends |
| `start`: the terminal of the host not passed on | only a test gives the host a terminal |
| `doctor`: the line of a port forward that failed not passed through `hide_route` | what a route says when it fails names no host |
| `portforward`: the routes are not told to stop at Ctrl-C | the ports stop waiting by themselves, and the run ends as fast |
| `portforward`: a port opened again is logged as opened again | a port that is back says so with another event, so there is one row in both |
| `portforward`: the command of a saved password is not told to stop | needs a saved password, so the program: a Root case |
| `doctor` logs in through a browser | needs a server of a browser login: not tested |
| `expose` serves with the credential variables, or without naming the TLS key file | seen by a call that a running start carries out, and with TLS: the Root cases |

`doctor` never makes a login in a browser: `doctor_never_makes_a_login_in_a_browser` (ksproxy/tests/commands_program.rs).

## test/expose-run.test.js

| Case | Covered by |
| --- | --- |
| one target of a project exposed: the network sees and calls it alone, a local agent all of them | `one_target_of_a_project_exposed_is_all_the_network_sees_and_calls` (expose_run.rs) |
| two of three targets: start ends and begins again while expose stays, a running call ends with its session | `start_ends_and_begins_again_while_expose_stays_and_a_running_call_ends_with_its_session` (expose_run.rs); no call gets a credential variable: also `no_project_is_served_with_a_credential_variable_of_any_inventory` (src/expose_cli.rs) |

## test/credentials-start.test.js, what `doctor` says

The cases through `start` are the part start.

| Case | Covered by |
| --- | --- |
| start and doctor warn for the old fields, those of a reviewer and of a port forward too | `doctor_warns_once_for_each_old_field_those_of_a_reviewer_and_of_a_port_forward_too` |
| doctor reads a source of credentials | `doctor_reads_a_source_of_credentials` |

## 0.29.0: the kinds of the owner (the cases of the commands)

| Case | Covered by |
| --- | --- |
| own-kinds-inventory: check, list, validate and doctor work with the own kind of the inventory | `check_list_and_validate_work_with_the_own_kind_of_the_inventory`, `doctor_opens_and_checks_a_target_of_an_own_kind` |
| own-kinds-inventory: list of an own kind leaves out a project without it, and says when a project has none of its targets | `list_of_an_own_kind_leaves_out_a_project_without_it` |
| own-kinds-inventory: check with no inventory file, or one that does not load, keeps to the usage or says why | `check_with_no_inventory_file_or_one_that_does_not_load` |
| own-kinds-inventory: start of another target runs in a project with own kinds, and portforward opens its ports there | parts start and inventory |
| own-kinds-inventory: the picker shows a group for an own kind, --all takes it, and there is no flag for it | part start |
| own-kinds-start: validate says that a missing secret of a target of an own kind is missing | `check_list_and_validate_work_with_the_own_kind_of_the_inventory` |
| own-kinds-start: check of a target of an own kind says whether a command would be allowed | `check_list_and_validate_work_with_the_own_kind_of_the_inventory` |
| own-kinds-start: the health loop of start and ksproxy status give targetState the kinds that hold the own kind | `status_shows_the_label_of_an_own_kind_that_the_session_names`; the health loop: part start |
| own-kinds-start: session.json names the own kinds; a session without one has no kinds field | part start |
| own-kinds-review: check of a target of an own kind with a review says that a running session asks the reviewer | `check_of_a_reviewed_target_of_an_own_kind_says_that_a_session_asks_the_reviewer` |
| own-kinds-review: in a started session the reviewer of a target of an own kind decides | parts start and wire |
| own-expose: expose gives such a word to the usage | `expose_shows_the_usage_for_a_word_that_is_no_kind_of_the_project` |
| own-doc: every sample call of the page is decided as the page says | `every_sample_call_of_the_page_of_own_kinds_is_decided_as_the_page_says` |
| own-doc: every inventory passes the validation; each refusal text is what the code says | parts inventory and base |
| doctor.js: `checking: true` | `every_open_of_doctor_is_told_that_it_is_checking` |
| portforward-cli.js: the printers are verbose | `portforward.rs`, the cases with a DOWN line (they tell the difference once part log is merged) |
