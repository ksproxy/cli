# The cases of the JavaScript tests of the part ssh

`replay` is `tests/replay.rs`: every call that the JavaScript test makes to the kind, against what Node answered (`tests/cases/record.sh` records them). The number is how many different calls. What such a test asserts beyond the kind (the program that then runs, the text of a tool answer, the log) belongs to the parts agent and start.

Random calls: `tests/random/make-*.mjs` makes them with the answers of Node, a small file of each stands beside it, and `KSPROXY_RANDOM` names a folder with larger ones (`words-1.jsonl.gz`, `calls-1.jsonl.gz`, `questions-1.jsonl.gz`, `tunnels-1.jsonl.gz` and so on).

Lines without a test: in `src/askpass.rs` the wait after a connection that the system could not give (no free file descriptor), and a second try of a write that the system did not take at once (an answer is far shorter than its buffer); in `src/listener.rs` the same wait after a connection that the system could not give; in `src/master.rs` a connection whose start `ps` does not give (it ended just then; its entry stays as it is), and a clean-up whose socket already has another open or close; in `src/shared.rs` the way without an entry in `begin` (no entry is ever taken out of the table). The lines of `src/stream.rs` between the fork and the exec of ssh run in the child, where nothing counts them; `stream::an_ssh_gets_the_small_environment_and_a_session_of_its_own` tests them.

What Node always runs to its end can be dropped half way in Rust. The tests of that have no case in the JavaScript: `askpass::a_login_that_is_dropped_without_its_end_gives_the_value_to_nobody`, `askpass::a_login_that_ended_and_says_that_nothing_was_given_gives_nothing_later`, `askpass::a_helper_that_is_dropped_without_its_close_leaves_nothing`, `master::an_open_that_is_dropped_leaves_no_ssh`, `master::an_open_that_is_dropped_after_its_ssh_leaves_no_connection`, `master::an_open_right_after_one_that_was_dropped_keeps_its_connection`, `route::an_open_that_is_dropped_ends_its_reader`, `open::an_open_that_is_dropped_during_the_check_of_init_leaves_no_connection`, `open::an_open_that_is_dropped_after_a_failed_init_leaves_no_connection`, `shared::connections_that_are_dropped_without_their_close_are_closed`, `stream::a_port_that_is_dropped_leaves_nothing`. A stream that is no ssh, as one through a cluster, goes through the port in `stream::the_port_takes_a_stream_that_is_no_ssh`, `stream::a_failure_or_a_destroy_of_a_stream_that_is_no_ssh_closes_its_client` and `stream::the_release_of_the_port_ends_a_stream_that_is_no_ssh`. A panic in the code of a route, and a runtime that ends under the port: `stream::a_panic_in_a_route_closes_its_client_only`, `stream::a_port_whose_runtime_ended_closes`, `stream::a_client_at_the_end_of_the_runtime_does_not_block_the_port`. A panic in the code that asks the owner, gives a saved password, removes a key or shows a line: `askpass::a_question_that_panics_ends_its_login_only`, `shared::an_open_that_panics_can_be_tried_again`, `shared::an_open_that_panics_after_its_login_leaves_no_ssh`, `shared::an_open_that_panics_after_its_login_leaves_no_key`, `shared::a_panic_at_the_removal_of_a_key_leaves_no_connection_open`, `route::a_panic_at_one_line_loses_that_line_only`. The repeats of a SIGKILL, which only macOS needs, are tested on every system with a slow stand-in: the unit tests of `src/stream.rs`.

A row that names another part is a case of that part's own files: its tests start the whole program, or read an inventory. What such a case needs of this crate is tested here with the functions themselves. The tunnels of `sql`, `mongodb`, `redis` and `http` are cases of those kinds.

## test/ssh-connection-words.test.js

| Case | Covered by |
| --- | --- |
| connectionNames: the words of the host, the flags that name a connection and the settings that do | `words::connection_names_answers_as_node` |
| a line that names the host, user, port, a jump host and an address shows none of them | `words::a_line_that_names_the_connection_shows_none_of_it` |
| a line without them is unchanged, a port is only a whole number, and the longest name goes first | `words::a_line_without_them_stays_a_port_is_a_whole_number_and_the_longest_name_goes_first` |

## test/ssh-init.test.js

| Case | Covered by |
| --- | --- |
| the limits and the answer of the check are fixed | `kind::the_limits_and_the_programs_of_init_are_those_of_node`, `open::a_target_with_init_opens_only_when_init_runs` |
| NOT_AFTER_FIRST is exactly this list, in this order | `kind::the_limits_and_the_programs_of_init_are_those_of_node` |
| parseInit keeps the words of each entry joined by single spaces, tabs too | `answers::init_answers_as_node` |
| ten entries are kept and eleven are refused | `kind::the_limits_and_the_programs_of_init_are_those_of_node` |
| a value that is not a list of 1 to 10 is refused with the shape text | `answers::init_answers_as_node` |
| an entry that is not a command is refused with its place | `answers::init_answers_as_node` |
| an entry that the tokenizer refuses gives its message after the place | `answers::init_answers_as_node` |
| a word that zsh may rewrite is refused in any entry | `answers::init_answers_as_node` |
| a later entry may not start with a program of NOT_AFTER_FIRST, by its name after the last "/" | `kind::the_limits_and_the_programs_of_init_are_those_of_node` |
| usableInit gives undefined for undefined, else what parseInit gives, and throws for a value that is not usable | `answers::init_answers_as_node` |
| initInput joins the other entries and the command with " && " and ends with a newline | `answers::init_answers_as_node` |
| the inventory keeps the clean list right after jumps, and a target without init has no init key | `replay`, 6 |
| the inventory refuses each bad value with the place of the target | `replay`, 10 |
| "any" is refused with init, after the shape and before the entries | `replay`, 3 |
| a first entry that opens a shell is kept, and so are later entries that set the shell up | `replay`, 6 |
| init is an unknown key on a local target | the kind local: part local |
| record keeps init after jumps, and has no init key without it | `replay`, 3 |
| an allowed decision is exactly the one without init: it never carries init | `replay`, 6 |
| a session target whose init is not usable is refused, and nothing else is looked at | `replay`, 8 |
| the order of the refusals: jumps not usable first, then init not usable, then the "any" of jumps, then the "any" of init | `replay`, 4 |
| a word that zsh may rewrite is refused on a target with init, with the text of jumps when it has both | `replay`, 8 |
| without init the command is exactly what it always was | `replay`, 4 |
| with one entry the first entry is on the command line and the command alone on standard input | `replay`, 2 |
| with three entries the other two come before the command on standard input | `replay`, 2 |
| with jumps and init the prefix comes before the first entry | `replay`, 2 |
| the decision that reviewStep makes after a yes runs through init | `replay`, 2 |
| a target whose init is not usable makes command throw | `replay`, 3 |
| checkExtra gives the two lines with init, and the old ones without; the line names the target, never its host | `replay`, 10 |
| agentSection has the line with init, after the line of jumps and before the review line, and not without | `replay`, 3 |
| ksproxy check prints the rule and the two lines of init | `replay`, 5 |

## test/ssh.test.js

| Case | Covered by |
| --- | --- |
| masterArgs | `answers::the_words_of_master_answer_as_node` |
| controlArgs and execArgs | `answers::the_words_of_master_answer_as_node` |
| sshConfigText has the credential-free block per target | `answers::the_words_of_master_answer_as_node` |
| master lifecycle with the stub | `master::a_connection_opens_answers_and_closes` |
| openMaster reports a failing host | `master::an_open_says_why_it_failed` |
| closeMaster never throws when the binary is missing | `master::a_close_never_fails_and_removes_what_it_can` |

## test/ssh-extra.test.js

| Case | Covered by |
| --- | --- |
| closeMaster never throws: a broken environment still removes the socket file | an environment is never none here: the type rules it out; `master::a_close_never_fails_and_removes_what_it_can` |
| closeMaster never throws: a socket path that cannot be removed is left alone | `master::a_close_never_fails_and_removes_what_it_can` |
| openMaster reports a program that cannot be started | `master::an_open_says_why_it_failed` |
| openMaster reports a connection that exits cleanly but is not open afterwards | `master::an_open_says_why_it_failed` |
| openMaster reports ssh exiting with an error code and succeeds with the stub | `master::an_open_says_why_it_failed` |

## test/jumps-ssh.test.js

| Case | Covered by |
| --- | --- |
| jumpWords gives the fixed words around the options of the owner, and the server apart | `answers::the_words_of_master_answer_as_node` |
| one jump gives the exact prefix | `answers::the_words_of_master_answer_as_node` |
| two jumps give the exact prefix, innermost last | `answers::the_words_of_master_answer_as_node` |
| a jump without options has no double space | `answers::the_words_of_master_answer_as_node` |
| the connect timeout comes after the options of the user, so the first value wins | `answers::the_words_of_master_answer_as_node` |
| no jumps give an empty prefix | `answers::the_words_of_master_answer_as_node` |
| the limit is five | `kind::the_settings_of_a_jump_are_those_of_node`, `answers::the_words_of_master_answer_as_node` |
| a shape that cannot be used gives null | `answers::the_words_of_master_answer_as_node` |
| parseJump returns the options and the server | `answers::the_checks_of_a_connection_answer_as_node` |
| the supported settings are exactly the listed ones | `kind::the_settings_of_a_jump_are_those_of_node`, `answers::the_checks_of_a_connection_answer_as_node` |
| a key in another letter case is accepted as written | `answers::the_checks_of_a_connection_answer_as_node` |
| a setting that is not listed is refused with the list | `answers::the_checks_of_a_connection_answer_as_node` |
| WarnWeakCrypto is not a setting of a jump, though options of a target accepts it | `answers::the_checks_of_a_connection_answer_as_node` |
| -o needs Key=Value with a value | `answers::the_checks_of_a_connection_answer_as_node` |
| a word that zsh may rewrite is refused | `answers::the_checks_of_a_connection_answer_as_node` |
| a flag that is not supported points to -o Key=Value | `answers::the_checks_of_a_connection_answer_as_node` |
| zshEqualsWord names the three shapes | `answers::the_checks_of_a_connection_answer_as_node` |
| a hop of -J or ProxyJump that starts with "-" is refused, with the key as written | `answers::the_checks_of_a_connection_answer_as_node` |
| a hop with a "-" inside, and a "%", are still accepted with the same result | `answers::the_checks_of_a_connection_answer_as_node` |

## test/jumps-tools.test.js

| Case | Covered by |
| --- | --- |
| one jump puts the fixed prefix before the command | `replay`, 2 |
| two jumps nest in order | `replay`, 2 |
| words that look like options land after the fixed "--" of the last hop | `replay`, 2 |
| extra words from a "..." rule come after the command | `replay`, 2 |
| a word that zsh may rewrite is refused and nothing runs | `replay`, 4 |
| allow "any" in the session is refused and nothing runs | `replay`, 1 |
| jumps that cannot be used are refused and the ssh program is never started | `replay`, 3 |
| these refusals carry neither unmatched nor argv | `replay`, 5 |
| the decision carries the prefix only for a target with jumps | `replay`, 5 |
| a target without jumps sends exactly the old command | `replay`, 2 |
| a call approved by the reviewer runs with the prefix | `replay`, 3 |
| a command with a word zsh may rewrite is never sent to the reviewer | `replay`, 3 |
| a command the reviewer refuses does not run | `replay`, 2 |
| list_targets and the usual refusals show no part of the jump text | `replay`, 6 |
| the audit entry holds the agent command and nothing of the jump | `replay`, 2 |

## test/jumps-inventory.test.js

| Case | Covered by |
| --- | --- |
| a target without jumps has no jumps key | `replay`, 2 |
| one jump is kept, and extra spaces are normalised | `replay`, 2 |
| several jumps with every supported option are kept in order | `replay`, 2 |
| every error names the entry and the field | `replay`, 6 |
| an entry that is not a plain command is refused with the tokenizer message | `replay`, 3 |
| an entry must start with ssh | `replay`, 2 |
| an unsupported or glued option is named and the supported ones are listed | `replay`, 4 |
| an option needs a value that does not start with "-" | `replay`, 3 |
| exactly one server must follow the options | `replay`, 4 |
| the server must pass the host check | `replay`, 2 |
| a word that starts with "=" is refused | `replay`, 4 |
| an entry that is not a command says what is expected | `replay`, 6 |
| a "~" is refused and the reason is given | `replay`, 1 |
| an option that is not a listed setting is refused | `replay`, 3 |
| "any" together with jumps is an inventory error, and "any" without jumps is not | `replay`, 3 |
| jumps is an unknown key on local and cluster targets | the kinds local and kubernetes: parts local and kube |
| a target with jumps may still use review | `replay`, 2 |
| a jump with a hop that starts with "-" is refused with the full text the owner sees | `replay`, 2 |

## test/identity-file.test.js

| Case | Covered by |
| --- | --- |
| checkIdentityFile: left out gives undefined; ~/ is expanded; a path with a space is kept whole | checks.js, part trunk: `ksp-base` CASES.md |
| checkIdentityFile: every refusal with its exact text | checks.js, part trunk: `ksp-base` CASES.md |
| checkSshOptions: left out gives an empty list; a list is kept in its order, a key in any case | `answers::the_checks_of_a_connection_answer_as_node` |
| OPTION_SETTINGS is exactly the listed settings: those of a jump but IdentityFile, and WarnWeakCrypto last | `kind::the_settings_of_a_jump_are_those_of_node` |
| checkSshOptions: WarnWeakCrypto is kept in any letter case and in order, and its value is not checked | `answers::the_checks_of_a_connection_answer_as_node` |
| checkSshOptions: WarnWeakCrypto follows the common rules, with their exact text | `answers::the_checks_of_a_connection_answer_as_node` |
| checkSshOptions: every refusal with its exact text | `answers::the_checks_of_a_connection_answer_as_node` |
| masterArgs: the words of every mix of the two fields, in their order, and none without them | `answers::the_words_of_master_answer_as_node` |
| masterArgs: WarnWeakCrypto comes with the other settings of the owner, after the fixed three and before ServerAliveInterval | `answers::the_words_of_master_answer_as_node` |
| openMaster gives the words to the ssh that opens the connection only, before --, and none without the fields | `master::the_owners_words_go_to_the_ssh_that_opens_only` |
| openMaster refuses a missing file, a folder and a named pipe before anything runs, and nothing hangs | `master::a_key_file_that_is_none_starts_nothing` |
| openMaster never reads the file: a file with mode 0000 passes the check | `master::a_key_file_that_is_none_starts_nothing`, as an ordinary user |
| the ssh kind accepts and keeps both fields, keeps them out of its record, and still refuses an unknown key | `replay`, 10 |
| the kubernetes tunnel accepts and keeps both fields, and still refuses an unknown key | part kube |
| openCluster gives both fields of its tunnel to openMaster; the handle keeps neither | part kube |
| checkTunnel of a service target accepts and keeps both fields, and only when they are given | `answers::the_checks_of_a_connection_answer_as_node` |
| the same-server rule of service tunnels: every target behind one first server gives the same fields, or none | `replay`, 2 |
| sharedMasters opens the connection of a first server with the fields given to its first open | `shared::the_connection_opens_with_the_fields_of_its_first_open` |

## test/ssh-askpass.test.js

| Case | Covered by |
| --- | --- |
| the limits of the helper | `helper::the_limits_of_the_helper` |
| fitsOneLine: one line of at most 1023 bytes without CR, LF or NUL | `helper::fits_one_line_answers_as_node` |
| without an argument the helper ends with 0 at once and writes nothing: the trial | `helper::without_an_argument_it_ends_at_once` |
| the helper sends token, pid and question as one line and prints the answer with a line end | `helper::it_sends_one_line_and_prints_the_answer` |
| an empty answer is printed as an empty line | `helper::an_empty_answer_is_an_empty_line` |
| an answer that comes in pieces, with bytes after its line end, is read up to the line end | `helper::an_answer_in_pieces_is_read_up_to_its_line_end` |
| a question that would make the line longer than 4 KiB is sent as long, without its text | `helper::a_long_question_is_sent_without_its_text` |
| missing or broken arguments and variables give no output and exit 1, and nothing is sent | `helper::broken_arguments_and_variables_send_nothing` |
| no socket, a socket that closes without an answer, and a broken answer give no output and exit 1 | `helper::a_socket_that_gives_no_answer_or_a_broken_one_gives_nothing` |
| askOnce gives up after its time limit when no answer comes | `helper::ask_once_gives_up_after_its_time_limit` |
| askOnce gives the answer of a server that answers in time | `helper::ask_once_gives_up_after_its_time_limit` |
| importing the helper from a process without a script file runs nothing and throws nothing | no such thing in Rust: the program starts as the helper only when `KSPROXY_PART` says so (`ksp-base` `self_part`) |
| startedAsProgram: the script that Node runs, never inside a program file, where every module has the url of the program | no such thing in Rust, as above |

## test/ssh-askpass-server.test.js

| Case | Covered by |
| --- | --- |
| the texts of a login that ends | login-texts.js, part trunk: `ksp-base` `login_texts::tests`; the two numbers: `askpass::a_password_question_of_openssh_is_one_and_nothing_else` |
| endText: the text of the login first, then after it got, then the exit code | login-texts.js, part trunk: `ksp-base` `login_texts::tests::a_login_ends_with_its_own_error_then_the_value_then_the_code` |
| PASSWORD_RE matches the password questions of OpenSSH and nothing else | `askpass::a_password_question_of_openssh_is_one_and_nothing_else`, `askpass::random_questions_answer_as_node` |
| decide: the password only for a password question of the started ssh, once | `askpass::the_functions_answer_as_node` |
| sshPasswordProblem: one line of at most 1023 bytes without CR, LF and NUL | `askpass::the_functions_answer_as_node` |
| questionText: every line cleaned and cut, the target first, (hidden) last | `askpass::the_functions_answer_as_node` |
| questionText of a jump: the first line says the question comes from a jump on the way to the target | `askpass::the_functions_answer_as_node` |
| shellQuote and programText: the program of the plan, each path quoted for /bin/sh | `askpass::the_functions_answer_as_node` |
| the server makes the socket 0600 and the program file 0700, and close removes both | `askpass::the_socket_and_the_program_are_private_and_close_removes_both` |
| an old file at the socket path is removed first | `askpass::the_helper_is_this_program_when_no_other_is_named` |
| the server fails cleanly without a socket folder, without a session folder, and when chmod fails | `askpass::it_fails_cleanly_without_its_folders` |
| the environment of a login: the four variables, a token of its own, no SSH_ASKPASS_PROMPT, no value | `askpass::a_login_has_an_environment_of_its_own_without_the_value` |
| given only once the value was handed to the helper: a write that fails after it was queued is no answer | `askpass::a_write_that_finds_no_reader_is_no_answer`, `askpass::an_answer_that_was_read_is_always_given` |
| a login refuses a value that is empty or that ssh cannot take | `askpass::a_value_that_ssh_cannot_take_makes_no_login` |
| the stand-ins run their script in their own process; ps names ssh in the arguments of one and not of the other | a fact about the stand-in of the tests, not about ksproxy; `askpass::without_an_answer_the_asking_ssh_is_ended_and_no_other` stands on it |
| the password question of the started ssh gets the value, and nothing of it is in an argument, a variable or a file | `askpass::the_password_question_gets_the_value_and_it_is_nowhere_else` |
| the password question again ends the login: the server refused, and that ssh is ended | `askpass::the_password_question_again_ends_the_login_and_its_ssh` |
| the question of a jump, another pid, is never given the value: it goes to other | `askpass::the_question_of_a_jump_never_gets_the_value` |
| a question before started is not given the value | `askpass::a_question_before_started_does_not_get_the_value` |
| another question: its answer from other, an empty line too, but never an empty password | `askpass::another_question_gets_its_answer_but_never_an_empty_password` |
| other that gives no answer, a broken one, or throws: the question was not answered | `askpass::no_answer_or_a_broken_one_ends_the_login` |
| at a reconnect (other null) another question ends the login | `askpass::at_a_reconnect_another_question_ends_the_login_and_its_token` |
| the stop of other fires when the helper connection closes, and when the login ends | `askpass::a_question_stops_when_the_helper_goes_and_when_the_login_ends` |
| an answer that cannot be written any more: the ssh helper gave no answer | `askpass::an_answer_that_finds_no_helper_any_more_is_none` |
| a wrong token, a token after end, and two logins at once with each its own token | `askpass::a_token_is_good_for_its_own_login_only` |
| a line over 4 KiB, no line, and a broken line close the connection and touch no login | `askpass::a_line_that_cannot_be_read_touches_no_login` |
| a client that keeps its side open after the answer is dropped after the time limit | `askpass::a_client_that_keeps_its_side_open_is_dropped_after_the_limit` |
| a question that is too long or cannot be read ends its login: ssh asked a question that ksproxy cannot show | `askpass::a_question_that_cannot_be_shown_ends_its_login` |
| the real helper sends a question over 4 KiB as long: the login says it cannot show it | `askpass::the_helper_sends_a_long_question_as_long` |
| at most MAX_ASK_CONNECTIONS connections are open at once | `askpass::at_most_eight_connections_are_open_at_once` |
| close ends every login that runs, its questions and its connections | `askpass::close_ends_every_login_its_questions_and_its_connections` |
| when the helper gets no answer the asking ssh is ended: no socket, a closed one, no answer | `askpass::without_an_answer_the_asking_ssh_is_ended_and_no_other` |
| the trial with Node gone fails and leaves its caller alive, also one named ssh | `askpass::the_trial_fails_without_its_program_and_leaves_its_caller_alive` |
| the trial with Node there ends with 0 and writes nothing | `askpass::the_trial_ends_with_0_and_asks_nothing` |
| SSH_ASKPASS_PROMPT=none, a notice of ssh, ends quietly and asks nothing | `askpass::the_trial_fails_without_its_program_and_leaves_its_caller_alive` |
| a program file whose paths have a space and a quote works | `askpass::a_program_whose_path_has_a_space_and_a_quote_works` |
| terminalQuestion asks in the terminal, hidden, and gives what was typed | `askpass::a_question_in_the_terminal_gives_what_was_typed`; the reading of the keys is terminal.js: part secrets |
| the question of the started ssh is not a jump; one of another pid is, and so is one before started | `askpass::a_question_of_another_pid_or_before_started_is_one_of_a_jump` |
| terminalQuestion: cancelled, stopped or too long is no answer; no terminal says so | `askpass::a_question_in_the_terminal_gives_what_was_typed`; the reading of the keys is terminal.js: part secrets |
| a login with the terminal: the host key answered, the password from the store, no terminal ends it | `askpass::a_login_with_the_terminal` |
| questionOpen: true while a question waits for its answer, false before and after | `askpass::a_question_is_open_while_it_waits` |
| programText inside a program file: the program itself runs as the helper, told by KSPROXY_PART | `askpass::the_functions_answer_as_node` |
| the program text of a program file, run by /bin/sh: the part, the words and the exit code of the program | `askpass::the_program_file_gives_the_part_the_words_and_the_exit_code` |

## test/ssh-block.test.js

| Case | Covered by |
| --- | --- |
| block is a key of the kind: a missing list and [] give [], a list is copied, anything else is an error | `replay`, 11 |
| block wins over a matching rule, a regex rule, a rule that names a word and "any" | `replay`, 12 |
| block wins on a target with jumps and with init, and the command is not sent | `replay`, 6 |
| a blocked command is never sent to a reviewer: no unmatched mark, and reviewRoute gives null | `replay`, 3 |
| block is tried after the words are read and the target is judged usable, and before every other check | `replay`, 27 |
| the plain matcher of a block rule is matchRule on the words, a literal \* is a word | `replay`, 8 |
| a slow regex block rule counts as matching, with the text that says why; a command over 1000 characters too | `replay`, 6 |
| only narrower (a): no block, a missing block and [] decide as the head did, every field the same | `replay`, 94 |
| only narrower (b): with block a command is refused with the block text, or decided exactly as without the field | `replay`, 329 |
| block opens nothing: a command that no rule allows is not allowed by a block rule, and the first matching rule is named | `replay`, 2 |
| forms a block rule does not see: sudo, a full path, a shell, xargs and env, case, a flag after a star | `replay`, 17 |
| on a target with init the block rules see the words of the whole line: a second command after ; or \| is not seen | `replay`, 12 |
| words that cannot be told apart by a block rule: no word is empty, none holds a space, a quote is part of a word | `replay`, 5 |
| the warnings: a slow or never matching block rule first, then the old warnings, then an allow rule that a block rule makes dead | `replay`, 11 |
| the warning of a block rule that never matches: a token with a control character | `replay`, 6 |
| the warnings of allow stay as before for a target without block | `replay`, 3 |
| the agent notes: one line after the allowed line for a target with a block list, none without | `replay`, 5 |
| the record carries block only when it is not empty, and the session target decides with it | `replay`, 12 |
| ssh_exec: a blocked call is refused and no ssh runs, also with "any" and review; other calls run as before | `replay`, 11 |
| under "any" the shell of the server reads quotes, backslashes, variables and $( ) after the block rules looked | `replay`, 15 |
| on a target with an allow list the same forms are refused as not plain, unless a rule writes them | `replay`, 9 |
| the warning of a regex block rule that surely never matches: a space at the start or end, two spaces, a tab, a line break | `replay`, 57 |
| the limit in the texts is true: a command whose words joined are over 1000 characters is blocked by a warned regex rule | `replay`, 38 |
| no warned pattern matches any command of a table, and the silent patterns that can match do | `replay`, 22613 |
| the example of the page loads without a warning, and does what the page says | `replay`, 13 |
| a rule whose first word is *, a wide regex or a rule that writes the assignment lets VAR=1 rm through, under a block rule | `replay`, 7 |

## test/ssh-named.test.js

| Case | Covered by |
| --- | --- |
| the pipe of a rule: ps aux \| grep * allows ps aux \| grep java, sent as the words joined by single spaces | `replay`, 7 |
| ps aux ; reboot is refused under ps aux ... and under regex(ps .*), as a fixed refusal | `replay`, 5 |
| a regex rule names a word that it writes out, only at the place where it writes it | `replay`, 8 |
| a regex rule names a word only where the written place of the pattern matched it, through the shared matchNamed | `replay`, 12 |
| two words that are not plain: named only when one alternative writes both of them | `replay`, 3 |
| a word that touches an open part of the pattern is not named: regex(-.*) refuses the word - as before | `replay`, 4 |
| a quote, a dollar, a backslash or a tilde in a word of the agent is refused | `replay`, 6 |
| a named first word that starts with "-" and a named word that zsh may rewrite pass | `replay`, 6 |
| a later rule may name what an earlier matching rule leaves unnamed | `replay`, 2 |
| on a target with jumps and without init a regex rule cannot name a word with shell syntax | `replay`, 4 |
| the inventory: a word rule that is not plain on a target with jumps and without init loads, with a warning | `replay`, 24 |
| the inventory: a regex rule that writes a word that is not plain, on a target with jumps and without init, gets a warning | `replay`, 62 |
| a line break, a carriage return, a vertical tab or a form feed in a word rule cuts it: no warning, and it works | `replay`, 9 |
| a word rule that holds a control character never allows anything: a warning, at start and check | `replay`, 4 |
| with init the standard input holds the pipe of the rule after the other entries | `replay`, 3 |
| with a real shell: the output is that of the pipe, without init and with init | `replay`, 4 |
| never wider: under *, ..., regex(.*), a regex with \S+ and "any" every built-in refusal decides as on the base commit | `replay`, 2656 |
| AGENT.md: a target whose rules may name a word that is not plain says so; the others keep the old line | `replay`, 8 |
| the warnings of a large regex rule: 1000 distinct parts and the same part 1000 times give the right answer | `replay`, 5 |

## test/ssh-password.test.js

| Case | Covered by |
| --- | --- |
| passwordEnv is kept on the target, and an entry without it has no such key | `replay`, 4 |
| passwordEnv follows the rule of the password of a database target | `replay`, 7 |
| with passwordEnv, StrictHostKeyChecking may only be yes, true or ask, in any letter case, or be left out | `replay`, 32 |
| secrets gives the variable, or nothing without the field; with an identityFile a reconnect may go without it | `replay`, 8 |
| record, the agent section and the opening text never name the variable | `replay`, 6 |
| open: a login that asked for the password and got it opens, and the server is known to work | `replay`, 2 |
| open: a login that never asked for the password opens with a WARN and says the value was not used | `replay`, 2 |
| open: a value that ssh refused fails with the secret named, and marks the server | `replay`, 2 |
| open: a question that was not answered fails without a secret named, and does not mark the server | `replay`, 2 |
| open: a stop after the value was given ends as stopped, with no secret named and no mark | `replay`, 2 |
| open: a value that is not one line is refused before ssh starts, with no value in the text | `replay`, 2 |
| open: without the helper the words and the environment are those of before | `replay`, 2 |
| open at a reconnect: an entry without the field opens as before, with BatchMode=yes and no question | `replay`, 2 |
| open at a reconnect: the saved value logs in through the helper, without BatchMode=yes | `replay`, 2 |
| open at a reconnect: every other question ends the login, the terminal is never asked | `replay`, 2 |
| open at a reconnect: a value the server refused fails with the text after it got NAME and the secret named | `replay`, 2 |
| open at a reconnect: a stop during the login ends as stopped and leaves no ssh behind | `replay`, 2 |
| open at a reconnect: with an identityFile and no value, the key alone is tried as before, with BatchMode=yes | `replay`, 2 |
| open at a start that could not ask: with an identityFile and no value, the key alone is tried with BatchMode=yes, no helper and no value | `replay`, 2 |
| open at a reconnect: with an identityFile and the value, the helper is used and the key comes first | `replay`, 2 |
| open: a closed helper is a failed open with its own text | `replay`, 2 |
| open: a question that was not answered after the value was given names no secret and marks no server | `replay`, 2 |
| open: the second password question ends the login as refused, names the secret and marks the server | `replay`, 2 |

## test/ssh-master-pid.test.js

| Case | Covered by |
| --- | --- |
| masterPid reads the pid that ssh -O check writes, and is null without it | `answers::the_words_of_master_answer_as_node` |
| openMaster gives the pid of the shared connection from its check, and null when ssh does not say it | `master::the_pid_of_the_connection_comes_from_its_check_and_its_exit_ends_it`, `master::a_connection_opens_answers_and_closes` |
| closeMaster with a working exit leaves no master process and no socket | `master::the_pid_of_the_connection_comes_from_its_check_and_its_exit_ends_it` |
| closeMaster stops the master by its pid when the exit hangs past exitMs, and removes the socket | `master::an_exit_that_hangs_is_followed_by_a_stop_of_the_pid` |
| closeMaster without a pid does as before: a hanging exit leaves the master, and the socket is removed | `master::an_exit_that_hangs_is_followed_by_a_stop_of_the_pid` |
| closeMaster never signals a live process whose command line does not hold the socket path whole | `master::only_a_process_that_holds_the_socket_is_signalled` |
| closeMaster sends SIGKILL to a master that outlives SIGTERM and still holds the socket path | `master::a_process_that_outlives_sigterm_gets_sigkill_while_it_holds_the_socket` |
| stopMaster sends no SIGKILL to a process whose command line no longer holds the socket path after SIGTERM | `master::a_process_that_outlives_sigterm_gets_sigkill_while_it_holds_the_socket` |
| closeMaster uses only a pid that is a positive integer | `master::only_a_process_that_holds_the_socket_is_signalled`; the type rules the others out |
| stopMaster sends nothing but signal 0 to a process that does not hold the socket path | `master::only_a_process_that_holds_the_socket_is_signalled` |
| stopMaster stops at a signal that cannot be sent, and at a process whose command line cannot be read | `master::only_a_process_that_holds_the_socket_is_signalled` (a process that ended); a signal that the system refuses has no stand-in here: the loop then returns |
| the ssh kind keeps the pid of its connection, and its close stops the master while the exit hangs | `open::a_target_opens_answers_and_closes_by_its_pid` |

## test/ssh-master-askpass.test.js

| Case | Covered by |
| --- | --- |
| without askpass the words and the environment of the ssh are those of before, byte for byte | `master::the_owners_words_go_to_the_ssh_that_opens_only` |
| masterArgs with password: BatchMode=no and one prompt before the options, the methods after them without a key | `answers::the_words_of_master_answer_as_node` |
| the password question of the started ssh gets the saved value: it opens, and the value is in no word or variable | `master::the_password_question_gets_the_value_and_no_word_or_variable_holds_it` |
| a wrong value: ssh failed after it got the value | `master::a_wrong_value_names_the_secret_and_marks_the_server` |
| a wrong value at a server that asks twice (PAM): the server refused it, sent once | `master::a_wrong_value_names_the_secret_and_marks_the_server` |
| a key that was enough: nothing asked, given false, and no method forced | `master::a_key_that_is_enough_leaves_the_value_unused` |
| the host key question goes to other, with the target; at a reconnect it ends the login | `master::the_other_questions_go_to_the_owner_and_none_at_a_reconnect` |
| the question of a jump, another pid with the words of a jump, never gets the value | `master::the_other_questions_go_to_the_owner_and_none_at_a_reconnect`, `master::enter_alone_at_the_password_of_a_jump_is_no_answer` |
| the trial of the program file: when it fails nothing runs and the session folder is named | `master::a_helper_that_cannot_run_starts_no_ssh` |
| a stop by the owner stays stopped, also during a question; the question ends with it | `master::a_stop_during_a_question_ends_the_question_before_the_clean_up` |
| a stop by the owner during the trial: stopped, and no ssh | `master::a_stop_or_the_end_of_the_helper_ends_the_trial` |
| the end of the helper during a login (close of start) stops that ssh: stopped | `master::the_end_of_the_helper_during_a_login_is_a_stop` |
| a helper refused for the limit of connections: the program file ends the ssh, and the text says so | `master::a_helper_that_finds_no_place_is_no_answer` |
| with askpass and batch, askpass wins: passwords stay on, and the helper is the only one asked | `master::the_password_question_gets_the_value_and_no_word_or_variable_holds_it` |
| the fake: with BatchMode=yes it asks nothing and fails, as ssh does | `master::an_ssh_that_may_not_ask_asks_nothing` |
| the other ways out with askpass: a key file, a spawn error, a failure before the question; the login ends each time | `master::the_ways_out_before_a_question_keep_their_text` |
| a question left open when the time limit ends the ssh: the question of ssh was not answered | `master::a_question_that_is_open_at_the_time_limit_was_not_answered` |
| the time limit with no question open keeps the text of the code, also after a SIGKILL | `master::the_time_limit_without_a_question_keeps_the_text_of_the_code`, `master::the_time_limit_after_the_value_says_that_ssh_got_it` |
| the question of the ssh is stopped as soon as the ssh ends, before its connection is cleaned up | `master::a_stop_during_a_question_ends_the_question_before_the_clean_up` |
| the end of the login during the trial stops the trial, and no ssh runs | `master::a_stop_or_the_end_of_the_helper_ends_the_trial` |
| masterArgs: password drops batch, so the password cannot be switched off | `answers::the_words_of_master_answer_as_node` |

## test/ssh-master-route.test.js

| Case | Covered by |
| --- | --- |
| routeMasterStderr: the standard error of the ssh of a connection goes to the function, line by line, and the later words of the background connection too, each once | `route::each_line_is_given_once_and_the_late_ones_too` |
| routeMasterStderr: at most 50 lines of a connection are given, then one line says that more were not shown | `route::at_most_50_lines_are_given_and_then_one_that_says_so` |
| a failed open leaves no reader and no line is lost: what the ssh said before it failed is given | `route::a_failed_open_loses_no_line` |
| without routeMasterStderr nothing is collected: the ssh keeps the terminal as before, and no file is made | `route::without_a_function_nothing_is_collected` |
| run with inherit and stderrFile: standard error is appended to the file, standard output stays with the terminal | exec.js, part trunk: `ksp-base` `exec::tests::standard_error_goes_to_a_file` |
| a reader ends when its file is removed, and a left-over .err file is no stale connection | `route::a_reader_waits_for_its_socket_and_ends_with_its_file`, `master::stale_sockets_are_closed_and_other_files_are_left` |
| an open again at once ends the reader of the open before it: nothing is said twice | `route::an_open_again_at_once_ends_the_reader_before_it` |
| the lines of the ssh come without the connection: host, user, port, jump host and address are taken out | `route::a_line_comes_without_the_key_and_without_the_connection` |
| routeMasterStderr: the key path is hidden before the connection is taken out of a line | `route::a_line_comes_without_the_key_and_without_the_connection` |

## test/ssh-master-timing.test.js

| Case | Covered by |
| --- | --- |
| a reader says so when the lines go past its limit after it was reached | `route::bytes_over_the_limit_that_come_later_are_said_too` |
| a reader waits for a socket that comes late, and ends when its file is gone | `route::a_reader_waits_for_its_socket_and_ends_with_its_file` |
| an open again ends the reader of the open before it at once | `route::an_open_again_at_once_ends_the_reader_before_it` |
| an open that fails after its socket came and went ends its reader once | `route::a_failed_open_loses_no_line` |
| a stop during the check of a new connection closes it | `master::a_stop_without_a_password_ends_the_ssh_and_a_connection_it_made` |
| a process without a command line to read gets no signal | `master::only_a_process_that_holds_the_socket_is_signalled` |

## test/ssh-init-run.test.js

| Case | Covered by |
| --- | --- |
| initCheckArgs: the isolation options, -T --, the host and the first entry, after the jump prefix with jumps | `answers::init_answers_as_node` |
| a shell that runs the echo gives ok, and its standard input is the other entries and the echo | `open::a_target_with_init_opens_only_when_init_runs` |
| other lines before and after the answer are fine, and so is a \r at its end | `open::only_a_line_that_is_the_answer_says_that_init_ran` |
| the answer only as part of a longer line, only on standard error, or not at all, is not ok | `open::only_a_line_that_is_the_answer_says_that_init_ran` |
| a code that is not 0 gives the code and the first line of standard error that is not empty | `open::a_failed_init_says_its_code_and_the_first_line` |
| the first line of standard error that is not empty is trimmed and cut to 200 characters, and not cleaned here | `open::a_failed_init_says_its_code_and_the_first_line` |
| without the shared connection the check fails with the text of ssh | `open::a_failed_init_says_its_code_and_the_first_line` |
| an end by a signal, a program that cannot start, and the time limit | `open::a_failed_init_says_its_code_and_the_first_line`, `open::init_ends_at_its_time_limit_and_at_a_stop` |
| a stop by the signal gives "stopped", before or while the check runs | `open::init_ends_at_its_time_limit_and_at_a_stop` |
| with a real shell: init ["sh", "cd /tmp"] runs the check and a command in /tmp | `open::with_a_real_shell_init_and_a_call_run_in_it` |
| with a real shell: a first entry that opens no shell does not run the check command | `open::with_a_real_shell_init_and_a_call_run_in_it` |
| with a real shell: a later entry that fails makes the check fail with a code, and the command does not run | `open::with_a_real_shell_init_and_a_call_run_in_it` |
| the ssh of the check gets the small environment: PATH, HOME, LANG, LC_ALL, TMPDIR and the KSPROXY_ values only | `open::the_ssh_of_the_check_gets_the_small_environment` |

## test/tunnel-route.test.js

| Case | Covered by |
| --- | --- |
| checkTunnel gives the host and the jumps, the jumps an empty list when there are none | `answers::the_checks_of_a_connection_answer_as_node` |
| checkTunnel refuses a value that is not an object, an unknown key and a bad host | `answers::the_checks_of_a_connection_answer_as_node` |
| checkTunnel refuses jumps that are not a list of at most five | `answers::the_checks_of_a_connection_answer_as_node` |
| checkTunnel refuses each jump as an ssh target does, with its place | `answers::the_checks_of_a_connection_answer_as_node` |
| the isolation options are exactly the ones of the design | `answers::the_words_of_tunnel_answer_as_node` |
| without jumps the shared connection itself connects: -W, the address, the token -- and the fixed name | `answers::the_words_of_tunnel_answer_as_node` |
| with one jump the first server runs one ssh with -W just before its server and nothing after it | `answers::the_words_of_tunnel_answer_as_node` |
| with two jumps each one is nested after the -- of the one before it, -W only in the last | `answers::the_words_of_tunnel_answer_as_node` |
| every word of the nested command is plain, so each shell on the way reads it as it is written | `answers::the_words_of_tunnel_answer_as_node`, `tunnel_words::random_routes_answer_as_node`, `tunnel_words::every_word_of_five_nested_jumps_is_plain` |
| a service address that is not host:port or [IPv6]:port is refused, and its value is never in the message | `answers::the_words_of_tunnel_answer_as_node`, `tunnel_words::random_routes_answer_as_node`, `shared::the_words_of_a_route_are_checked_when_the_connector_is_made` |
| an IPv6 address is refused with jumps: its brackets would reach a shell | `answers::the_words_of_tunnel_answer_as_node`, `tunnel_words::random_routes_answer_as_node` |
| jumps that are not a list of at most five, or a jump that breaks the grammar, are refused | `answers::the_words_of_tunnel_answer_as_node`, `tunnel_words::random_routes_answer_as_node`, `tunnel_words::the_message_of_a_word_or_a_jump_that_is_refused_never_holds_it` |
| a stream ssh whose socket is gone fails and reaches no host: the real ssh client | `tunnel_words::a_real_ssh_whose_socket_is_gone_reaches_no_host` (runs only where there is an ssh client, as in the JavaScript) |

## test/tunnel-stream.test.js

| Case | Covered by |
| --- | --- |
| openStream: 1 MiB of random bytes pass both ways unchanged, with jumps, and the fake checked every argument | `stream::a_mebibyte_passes_both_ways_with_jumps` |
| openStream: a reader that is slow holds the child back, and loses nothing | `stream::a_reader_that_is_slow_holds_the_ssh_back_and_loses_nothing` |
| openStream: half close passes both ways, without jumps | `stream::half_close_passes_both_ways` |
| openStream: the other side ends first, and what is written after that still arrives | `stream::what_is_written_after_the_other_side_ended_still_arrives` |
| openStream: a child that fails gives its stderr as the reason, capped, and is never blocked by it | `stream::an_ssh_that_fails_gives_its_standard_error_which_never_blocks_it`, `stream::what_came_before_a_failure_is_read_first` |
| openStream: a child that fails without a word, by a signal, or that cannot start, says so | `stream::an_ssh_that_fails_without_a_word_by_a_signal_or_that_cannot_start_says_so` |
| openStream: after a child that ended well, what is written is dropped and the stream ends when its user ends it | `stream::after_an_ssh_that_ended_well_what_is_written_is_dropped`, `stream::what_an_ssh_reads_no_more_is_dropped` |
| openStream: destroying the stream kills the child at once, and close comes after it is gone | `stream::a_stream_that_is_dropped_kills_its_ssh_at_once_and_what_it_started`, `stream::what_an_ssh_leaves_is_ended_while_its_number_is_taken`, `stream::a_stream_that_its_owner_ends_fails_for_its_user` |
| openStream: destroyed with much output that nobody read, the stream closes and its child is forgotten | `stream::a_stream_destroyed_with_much_output_that_nobody_read_closes`; forgotten: `stream::a_ksproxy_that_ends` |
| openStream: a child that ended while its output waited is forgotten too, once the stream is destroyed | `stream::a_stream_whose_ssh_ended_while_its_output_waited_closes_once_destroyed` |
| openStream: a child whose output ended is told that its input ended, and goes before the time is up | `stream::an_ssh_whose_output_ended_is_told_that_its_input_ended` |
| openStream: a child whose output ended is given a moment to exit, then killed | `stream::an_ssh_whose_output_ended_is_killed_after_a_moment` |
| openListener: closed while nobody holds it, and connect is never called then | `stream::the_port_is_open_on_the_loopback_address_only`, `stream::the_port_is_closed_while_nobody_holds_it` |
| openListener: 1 MiB both ways through the listener, half close, then nothing left after close | `stream::a_mebibyte_passes_through_the_port_and_nothing_is_left_after_the_close` |
| openListener: the gate, the release and a hold taken after close | `stream::the_gate_ends_with_its_last_hold_and_no_hold_counts_after_the_close` |
| openListener: connections kept by another process end with the call, and the next call has every place | `stream::connections_that_another_process_keeps_end_with_the_call` |
| openListener: a connection ends with the holds that were taken when it was made, whatever holds follow | `stream::a_connection_ends_with_the_holds_of_its_time` |
| openListener: once close was asked no connection is taken, although a call still holds the gate | `stream::once_a_close_was_asked_no_connection_is_taken` |
| openListener: at most 16 connections at once | `stream::at_most_sixteen_connections_are_open` |
| openListener: a client that leaves kills its child, and a failing child closes its client | `stream::a_client_that_leaves_ends_its_ssh_and_an_ssh_that_fails_closes_its_client`, `stream::an_ssh_that_fails_gives_its_place_back_though_its_client_stays` |
| openListener: when connect throws, the connection is closed; two listeners get two ports | `stream::the_port_is_closed_while_nobody_holds_it` |
| sharedMasters: one connection per first server, its socket named by a hash of the host | `shared::one_connection_per_first_server`, `shared::the_socket_is_named_by_a_hash_of_the_host`, `tunnel_words::random_routes_answer_as_node` |
| sharedMasters: a server that fails stays failed, a dead connection stays down, and connect refuses both | `shared::a_server_that_fails_stays_failed_and_a_dead_connection_stays_down` |
| sharedMasters: a check that fails once does not end the connection; a later check brings it back | `shared::a_check_that_fails_once_is_undone_by_a_later_one` |
| sharedMasters: after closeAll, and for a connection that never opened, check and answers stay false and run no ssh | `shared::a_connection_that_never_opened_or_is_closed_is_not_asked` |
| sharedMasters: closeAll stops a shared connection by the pid its open gave when the exit hangs | `shared::the_close_stops_a_connection_by_its_pid_when_the_exit_hangs` |
| sharedMasters: after closeAll nothing opens, for a host first seen by socketFor or a new one | `shared::a_connection_that_never_opened_or_is_closed_is_not_asked` |
| sharedMasters: a check that ends after closeAll began does not bring the connection back | `shared::a_check_that_ends_after_the_close_began_brings_nothing_back` |
| sharedMasters: once closeAll began, no connect works on any connection, also one whose close has not come yet | `shared::once_the_close_began_no_connection_gives_a_stream` |
| sharedMasters: an open that ends after closeAll began gives no connection to connect | `shared::an_open_that_ends_after_the_close_began_is_closed_again` |
| sharedMasters: the arguments of a route are checked when the connector is made | `shared::the_words_of_a_route_are_checked_when_the_connector_is_made` |
| sharedMasters: at most 8 connections with jumps at once over one shared connection, without a limit for the others | `shared::at_most_eight_streams_with_jumps_and_six_for_one_target`, `shared::a_stream_keeps_its_place_until_it_is_closed` |
| sharedMasters: one target holds at most 6 of the 8 connections with jumps, so another still connects | `shared::at_most_eight_streams_with_jumps_and_six_for_one_target` |
| sharedMasters: a socket path that is too long is an error before anything opens | `shared::a_socket_path_that_is_too_long_or_taken_is_an_error_before_anything_opens` |
| sharedMasters: two hosts whose hashes would give the same socket are refused | `shared::a_socket_path_that_is_too_long_or_taken_is_an_error_before_anything_opens` |

## test/tunnel-run.test.js

| Case | Covered by |
| --- | --- |
| without jumps the shared connection runs the words: -T -e none, the token --, the fixed name, then each word | `answers::the_words_of_tunnel_answer_as_node` |
| with one jump the first server runs one ssh, its server, the token --, then the words | `answers::the_words_of_tunnel_answer_as_node` |
| with two jumps each one is nested after the -- of the one before it, and the words come last | `answers::the_words_of_tunnel_answer_as_node`, `tunnel_words::every_word_of_five_nested_jumps_is_plain` |
| a word that a shell could read in another way is refused, and the word is never in the message | `answers::the_words_of_tunnel_answer_as_node`, `tunnel_words::random_routes_answer_as_node`, `tunnel_words::the_message_of_a_word_or_a_jump_that_is_refused_never_holds_it` |
| a jump of a run that uses -J or ProxyJump, in any written form, is refused before anything starts, with 1 and 2 jumps | `answers::the_words_of_tunnel_answer_as_node`, `tunnel_words::random_routes_answer_as_node`, `tunnel_words::the_message_of_a_word_or_a_jump_that_is_refused_never_holds_it` |
| quieted puts LogLevel=ERROR right after BatchMode=yes, and throws for words without it | `answers::the_words_of_tunnel_answer_as_node` |
| jumps that are not a list of at most five, or a jump that breaks the grammar, are refused | `answers::the_words_of_tunnel_answer_as_node`, `tunnel_words::random_routes_answer_as_node` |
| a run gives the result of the client on the server, the statement on its standard input and on no command line | `shared::a_run_gives_the_result_of_the_client_and_its_text_is_on_no_command_line` |
| the fake checks the exact words, and the run gets the env of a stream ssh | `shared::a_run_gives_the_result_of_the_client_and_its_text_is_on_no_command_line`, `shared::a_run_gets_the_environment_of_a_stream` |
| a word that is not plain is refused before any process starts | `shared::a_run_is_refused_before_anything_starts` |
| a gone shared connection refuses the run with the fixed text: a failed server, a failed check, closeAll | `shared::a_run_is_refused_before_anything_starts` |
| one target holds at most 6 runs at once, also without jumps, and a run that ended gives its place back | `shared::one_target_holds_at_most_six_runs` |
| runs and streams with jumps share the 8 places of one shared connection; a stream without jumps is not counted | `shared::runs_and_streams_with_jumps_share_the_places` |
| a run whose working folder cannot be made fails, and gives its place back | `shared::a_run_without_its_working_folder_fails_and_gives_its_place_back` |
| an ssh that fails on the route: the text of ssh is the reason, never the stderr of the result | `shared::an_ssh_that_fails_on_the_route_gives_its_text_as_the_reason_only` |
| every ssh of a run notes nothing below ERROR, so a run that works never names a server of the route | `answers::the_words_of_tunnel_answer_as_node`, `tunnel_words::every_word_of_five_nested_jumps_is_plain`: each ssh has `LogLevel=ERROR` right after its `BatchMode=yes`; the notes themselves are those of the stand-in of the JavaScript |
| a run stopped by its time limit whose ssh ended with 255 gives the fixed text and no reason | `shared::a_run_that_is_stopped_gives_the_fixed_text_and_no_reason` |
| a run stopped by its signal, killed without an exit code, gives the fixed text and no reason | `shared::a_run_that_is_stopped_gives_the_fixed_text_and_no_reason` |
| a program that is missing on the server, a client that fails, a time limit and the output limit | `shared::a_client_that_fails_a_time_limit_and_the_output_limit` |

## test/tunnel-open.test.js

| Case | Covered by |
| --- | --- |
| the stand-in kinds meet the contract | part start |
| routeText names the first server and the number of jumps | part start |
| routesOf gives the route of each selected target that has one, in the order start opens them | part start |
| checkRouteSockets checks the socket of every first server before anything opens | part start |
| openFirstServers opens each first server once, in order, and stops when asked | part start |
| a stream kind: the tunnel is { connect }, the trial runs through it, and close leaves no ssh | part start |
| a listener kind: the tunnel is { host, port, hold }, and the listener accepts only while held and not down | part start |
| tunnelControl and holdTunnel of an entry without a tunnel, or of none | part start |
| a first server that failed skips the target with the text of ssh, and says that it was the first server, never its host | part start |
| tunnelTo: a refusal, a throw, another shape and a broken address each skip the target, and nothing opens | part start |
| a listener that cannot open skips the target | part start |
| a trial whose ssh ended with an error is a failure of the route, with its reason on one line | part start |
| a trial whose connection could not be made is a failure of the route | part start |
| a trial that fails with no reason of its route, while the shared connection no longer answers, is a failure of the route | part start |
| a new server of a port forward: its failure and a shared connection that no longer answers name the port forward, never the server | part start |
| the check after a failed trial runs once and leaves the shared connection alone: a check that fails once does not stop the next target | part start |
| answers of the shared connections: false for a host never opened and after closeAll, else the check, which changes nothing | `shared::a_connection_that_never_opened_or_is_closed_is_not_asked`, `shared::a_check_that_fails_once_is_undone_by_a_later_one` |
| a stop during the check of the shared connection after a failed trial says nothing more | part start |
| a trial that fails through a route that works is a failure of the service | part start |
| a doctor hook that throws, gives another shape, or does not finish in time fails the trial | part start |
| a stop during the trial closes the tunnel and gives late, for both kinds | part start |
| a stop that comes while a failed trial waits for its reason gives late, and nothing is said | part start |
| a way out counts only when it and the reason are texts that are not empty | part start |
| tunnelChecked: a check sets down, and once the control was closed it stays down whatever a late check says | part start |
| closeTarget: the kind closes first, then its tunnel, within the limit of each | part start |
| openTarget with a tunnel: OPENING names the route, one WARN without a checked certificate, the entry gets the tunnel | part start |
| openTarget with a tunnel: the gate is held while open runs, and released after | part start |
| openTarget with a tunnel: a skip of the tunnel, a failed open, a late open and a throwing open close everything | part start |
| the log reader gives nothing for a log that is made but still empty | the stand-in of the JavaScript only |
| masters.openAgain: a connection that answers is kept, with one check and no exit, no new master | `shared::a_connection_that_answers_is_kept_at_a_reconnect` |
| masters.openAgain: a connection that does not answer is closed by its pid, then opened again with the setting given | `shared::a_connection_that_does_not_answer_is_closed_by_its_pid_and_opened_again` |
| masters.openAgain: two calls at once while the connection is down share one open, and open gives the same | `shared::two_reconnects_at_once_share_one_open` |
| masters.openAgain: a first server that failed is opened, a failure is kept for connector, and nothing closes what never opened | `shared::a_first_server_that_failed_is_opened_at_a_reconnect` |
| masters.openAgain after closeAll opens nothing, for a known host and a new one | `shared::a_connection_that_never_opened_or_is_closed_is_not_asked` |
| masters.openAgain: closeAll during the close of the old connection: nothing new opens, and closeAll waits for it | `shared::a_close_during_a_reconnect_opens_nothing_new_and_waits_for_it` |
| masters.openAgain: a stop, its signal, during the close of the old connection: nothing new opens | `shared::a_stop_during_a_reconnect_opens_nothing_new` |
| masters.openAgain: closeAll during its check of a connection that answers: the connection is not made open again | `shared::a_close_during_the_check_of_a_reconnect_keeps_it_closed` |
| masters.check: a check that began before an open again ended does not undo it | `shared::a_check_that_began_before_a_reconnect_does_not_undo_it`, `shared::a_check_that_began_before_a_reconnect_does_not_undo_a_kept_connection` |
| closeAll waits for a masters.openAgain whose -M runs, then closes the connection it opened: nothing is left | `shared::a_close_waits_for_the_ssh_of_a_reconnect_and_closes_what_it_made` |
| masters.openAgain: after a health check that failed, a connection that answers is open again at once, with only a check | `shared::a_connection_that_answers_is_kept_at_a_reconnect` |
| openMaster with a signal: a stop ends the -M at once, also after the -M ended, and nothing is left; one asked before runs no -M | `shared::a_stop_during_a_reconnect_opens_nothing_new`, `master::a_stop_without_a_password_ends_the_ssh_and_a_connection_it_made` |
| openTarget: a tunnel step that fails after the stop keeps its SKIPPED line at the begin, and is late at a reconnect | part start |

## test/ssh-password-routes.test.js

| Case | Covered by |
| --- | --- |
| inventory: a service tunnel takes passwordEnv, its route keeps the name, and the host key rule holds there too | part inventory |
| inventory: targets behind one first server must give the same passwordEnv; one that differs, or leaves it out, is refused | part inventory |
| inventory: a port forward takes passwordEnv for a new server and in the tunnel of a new cluster; through a target, that of the target | part inventory |
| credentialVariables: the names of the routes and of the tunnels of clusters; any object that validateInventory did not give throws | part inventory |
| keptValues: the value of a variable for the passwordEnv of each route of a slot, or of each connection given | part start |
| passwordWanted, clustersOf and firstServerLabel | part start |
| openFirstServers gives masters the label of the first route to each server | part start |
| refusedByServer, notNeeded and wayOutOf | login-texts.js, part trunk: `ksp-base` CASES.md |
| savedPasswordLogin: a login that cannot be made, one that worked, one refused, one at a stop, one that never asked | `master::a_wrong_value_names_the_secret_and_marks_the_server`, `master::a_key_that_is_enough_leaves_the_value_unused`, `master::a_stop_after_the_value_was_given_marks_nothing_and_leaves_no_ssh`, `shared::a_right_password_is_remembered_at_the_begin_and_a_refused_one_says_its_way_out` |
| lookedUpLogin: the memory first, then the value, then a stop, then the login with where the value came from | `ksp-base`: `password_login::tests::a_login_is_looked_up_after_the_memory_and_before_a_stop`, `shared::a_right_password_is_remembered_at_the_begin_and_a_refused_one_says_its_way_out` |
| sharedMasters: a route with passwordEnv opens nothing without the passwords or the helper, nor at a reconnect without its lookup | `shared::a_route_with_a_saved_password_opens_nothing_without_the_helper_or_the_value` |
| sharedMasters: through the fake ssh, a right value is remembered at the begin and not at a reconnect; a refused one says its way out | `shared::a_right_password_is_remembered_at_the_begin_and_a_refused_one_says_its_way_out` |
| clusterForwards: the own tunnel of a cluster gets the login, a value that opened is remembered, a refused one says its way out | part kube |
| openForwardProxy: an own tunnel with passwordEnv logs in through the helper and gives where the value came from | part kube |
| the kubernetes kind: a reconnect without the value of a tunnel with an identityFile tries the key alone and says why | part kube |
| sharedMasters: at a reconnect a route with an identityFile whose value is not found opens with the key alone, batch, or says why it failed | `shared::without_the_value_a_route_with_a_key_opens_with_the_key_alone` |
| the kubernetes kind: at a start that could not ask, a tunnel with an identityFile whose value is not found opens with the key alone, batch | part kube |
| sharedMasters: at a start that could not ask, a route with an identityFile whose value is not found opens with the key alone, batch, or says why it failed; one that asked is skipped | `shared::without_the_value_a_route_with_a_key_opens_with_the_key_alone` |
| openForwardProxy: at a start that could not ask, an own tunnel with an identityFile whose value is not found tries the key alone in batch; one that asked fails | part kube |
| openForwardProxy: at a reconnect an own tunnel with an identityFile whose value is not found tries the key alone; without one it fails | part kube |

## test/private-files-errors.test.js

| Case | Covered by |
| --- | --- |
| a shared connection with a key from a source opens nothing without a lookup, or when the lookup fails | `shared::a_key_from_a_source_opens_nothing_without_its_value`, `shared::a_key_from_a_source_is_written_for_each_open_and_goes_with_the_connection` |
| the proxy of the forwards with a kubeconfig from a source does not start without its private files | part kube |
| an open again of the forwards without a lookup gives the proxy none | part kube |
| a kafka client file from a source: an empty value is refused | the kind kafka: another part |
| the password values of a kafka client file are hidden whatever its source | the kind kafka: another part |
| a kafka open that cannot write its private file gives that error | the kind kafka: another part |
| an ssh open without private files gives its problem with the path as written | `open::a_target_that_is_not_whole_starts_nothing`, `open::a_key_from_a_source_is_placed_for_the_ssh_that_logs_in`; the text of an empty value: part secrets |
| a close during the lookup of a key opens nothing | `shared::a_close_during_the_lookup_of_a_key_opens_nothing` |
| an ssh target with an empty key from a source does not open | `open::a_target_that_is_not_whole_starts_nothing`, `open::a_key_from_a_source_is_placed_for_the_ssh_that_logs_in`; the text of an empty value: part secrets |
| the password values of a .properties file are read as Java reads them | the kind kafka: another part |
| a .properties file that ends in a continued line | the kind kafka: another part |

## test/tunnel-run-open.test.js

| Case | Covered by |
| --- | --- |
| the stand-in runs kind meets the contract | the stand-in kind of the JavaScript |
| a runs kind: the tunnel is { run }, the trial runs through it, and its result has no reason | part start; the runs themselves: `tests/shared.rs` |
| close stops every run that is still going, and waits until each ssh is gone | part start; the runs themselves: `tests/shared.rs` |
| a trial whose ssh fails on the route is a failure of the route, with the text of ssh on one line | part start; the runs themselves: `tests/shared.rs` |
| a trial whose run could not start is a failure of the route, with the fixed text | part start; the runs themselves: `tests/shared.rs` |
| a route whose jump uses -J or ProxyJump skips a runs target with the fixed text, and runs nothing | part start; the runs themselves: `tests/shared.rs` |
| a run whose working folder cannot be made rejects: in the trial the check failed, after it the kind gets the error | part start; the runs themselves: `tests/shared.rs` |
| a trial that fails on a route that works gives the reason of the kind as it is | part start; the runs themselves: `tests/shared.rs` |
| the trial of a runs kind has a step for the first server and each jump, and one more; the run is stopped at the end | part start; the runs themselves: `tests/shared.rs` |
| a first server that failed skips a runs target with the text of ssh and its name, and runs nothing | part start; the runs themselves: `tests/shared.rs` |
| a stop during the trial stops its run and gives late | part start; the runs themselves: `tests/shared.rs` |
| openTarget of a runs kind: OPENING names the route, no WARN about a certificate, open and the entry get the tunnel | part start; the runs themselves: `tests/shared.rs` |

## test/tunnel-run-start.test.js

| Case | Covered by |
| --- | --- |
| the stand-in runs kind meets the contract | parts start and inventory |
| a kind with tunnelRuns takes a route: the target is the same as without it, and the route is kept beside it | parts start and inventory |
| start opens runs targets through their routes, a call runs the client on the server, and Ctrl-C closes all | parts start and inventory |
| nothing of the route reaches the agent: session files, list_targets, answers, refusals, call entries | parts start and inventory |
| a trial that fails skips the target and its open never runs: the first server, the route, the client | parts start and inventory |
| a dead shared connection makes a runs target DOWN, and a call on it is refused with the fixed text | parts start and inventory |
| doctor opens a runs target as start does, checks it through a run, and names the layer that failed | parts start and inventory |

## test/tunnel-start.test.js

| Case | Covered by |
| --- | --- |
| the log reader gives nothing for a log that is made but still empty | part start |
| start opens the first servers one at a time, then each target: tunnelTo, the trial, open; Ctrl-C closes in reverse | part start |
| a first server that fails skips every target behind it with the text of ssh; the others open | part start |
| a trial that fails skips the target and its open never runs: the route, then the service | part start |
| a tunnelled target whose TLS check fails is SKIPPED with the reason and the way out of an untunnelled one | part start |
| a stop during the first-server phase closes what opened and opens no target | part start |
| a stop during the trial closes the listener and the stream, and open never runs | part start |
| a stop during open: a kind with close is closed again, a kind without one is closed by the core | part start |
| a dead shared connection makes its targets DOWN, a call on one fails cleanly, and they stay DOWN | part start |
| a shared connection whose check fails once comes back: DOWN, then UP, and a call works again | part start |
| nothing of the route or the port reaches the agent: session files, list_targets, answers, refusals, call entries | part start |
| --all-projects: a project left out after its shared connection opened leaves no process and no file${stop ? ', also when Ctrl-C comes meanwhile' : ''} | part start |
| a socket path of a first server that is too long stops start before anything opens | part start |
| doctor of one project while a session of another project uses the same first server | part start |
| doctor names the layer that failed: the first server, the route, the service | part start |
| doctor: a stop during the first-server phase, and a socket path that is too long | part start |
| doctor checks the socket path that start will use for a first server | part start |
| doctor says each socket path message once for an ssh target and a tunnelled target | part start |
| identityFile and options: the shared connection opens with them, a missing key skips the targets behind it, nothing reaches the agent | part start |

## test/tunnel-inventory.test.js

| Case | Covered by |
| --- | --- |
| the stand-in kind meets the contract | part inventory |
| a kind with tunnelTo: tunnel is taken off before validate and kept beside the target | part inventory |
| a route without jumps, a route with spaces in a jump, and a route with maxOutputKiB | part inventory |
| a route cannot be changed after it was validated | part inventory |
| tunnelRoute refuses an object that validateInventory did not give, a copy of one included | part inventory |
| every refusal of a route on a kind with tunnelTo, with its exact text | part inventory |
| tunnelProblem: a text it gives is an inventory error for that target | part inventory |
| a kind with tunnelTo and no tunnelProblem takes a route | part inventory |
| the other checks come in their order: maxOutputKiB, then the route, then the kind, then tunnelProblem | part inventory |
| a brokered kind without tunnelTo: tunnel is refused, for every such kind of this step | part inventory |
| http, elasticsearch and rabbitmq take a route: the target is the same as without it, and the route is beside it | part inventory |
| ssh and local refuse tunnel as an unknown key, as before; kubernetes keeps its own tunnel | part inventory |
| no copy, text or listing of the inventory or of its targets holds the route | part inventory |
| a session of a target with a route: session.json, AGENT.md, list_targets and the session files hold none of it | part inventory |
| a service tunnel jump with a hop that starts with "-" is refused with the full text the owner sees | part inventory |

## test/reconnect-tunnel.test.js

| Case | Covered by |
| --- | --- |
| the log reader gives nothing for a log that is made but still empty | part start; the connections themselves: `tests/shared.rs` |
| the shared connection is opened again only when it is down | part start; the connections themselves: `tests/shared.rs` |
| two reconnects at the same time while the shared connection is down open one new connection | part start; the connections themselves: `tests/shared.rs` |
| a first server that failed at start: a reconnect opens it once it lets ksproxy in, and the other target stays skipped until its own reconnect | part start; the connections themselves: `tests/shared.rs` |
| a reconnect during a stop opens no shared connection, also when it outlives the wait of the stop, and nothing is left | part start; the connections themselves: `tests/shared.rs` |
| a stop during the reconnect of an ssh target ends its ssh at once, and nothing is left | part start; the connections themselves: `tests/shared.rs` |
| a stop during the -M of a shared connection that a reconnect opens ends that ssh at once, and nothing is left | part start; the connections themselves: `tests/shared.rs` |
| a stop while a reconnect waits in its tunnel step for the -M that another reconnect started: no line of it after CLOSING | part start; the connections themselves: `tests/shared.rs` |
| at the begin of start, a stop during the -M of ${what} waits for that ssh, as before | part start; the connections themselves: `tests/shared.rs` |
| a stop during the route step of a reconnect: the target is not opened, and no line or audit entry of it comes after CLOSING | part start; the connections themselves: `tests/shared.rs` |
| the -M of a reconnect of ${what} cannot ask a question, and the -M at the begin of start is as before | part start; the connections themselves: `tests/shared.rs` |
| options cannot switch BatchMode off: the setting is refused in the inventory | part start; the connections themselves: `tests/shared.rs` |

## test/ssh-password-start.test.js

| Case | Covered by |
| --- | --- |
| start: a password from the variable logs in without a question, and nowhere else is it | part start |
| start: the session, the agent file and list_targets hold nothing of the password | part start |
| start: a typed password is asked once, hidden, and remembered after the target opened | part start |
| start: a wrong typed password skips the target with a way out, and is not remembered | part start |
| start: a wrong password from the variable says to change the variable | part start |
| start: the second target to the same server is not tried after a refused password, another server is | part start |
| start: ssh older than 8.4 skips the target before any question, and is looked at once | part start |
| start: ssh 8.4 and newer, and an unreadable version, open the target; no ssh -V without the field | part start |
| start: a value that is not one line of at most 1023 bytes is refused before ssh starts | part start |
| start: with a key that was enough, the typed value is not used, not remembered, and a WARN says so | part start |
| start: with an identityFile and no value, and no terminal to ask in, the key alone opens the target, in batch, with no helper | part start |
| start: with an identityFile and no value, and no terminal, a key that is refused fails with the target, the variable and no value | part start |
| start: with a terminal that can ask, an identityFile and no value still ask; Enter skips the target as before | part start |
| start: without an identityFile and no value, and no terminal, the target is skipped and no ssh starts | part start |
| doctor: with an identityFile and no value, the key alone is tried in batch: OK when it works, FAIL with the variable when it is refused | part start |
| start: no short-secret warning for a password that ssh alone gets | part start |
| start: another question of ssh goes to the terminal, hidden, and is never remembered | part start |
| start: an Enter alone at a question that is not a password question is an answer, an empty line | part start |
| start: a question of ssh without a terminal ends the login with a text | part start |
| start: a stop during the login ends the ssh and says nothing of the value | part start |
| start: an entry without the field opens as before: no helper, no ssh -V, the same words | part start |
| doctor: a password from the variable is used once and the check says OK; no value says it is not set | part start |
| doctor: a refused password shows the way out, and a later target to that server is not tried | part start |
| doctor: ssh older than 8.4 fails the target with the reason | part start |
| wayOutOf: one line by where the value came from, never a value | part start |
| readSecrets passes on where each value came from | part start |
| sshTooOld: below 8.4 only; nothing readable, or no program, counts as new enough | part start |
| loginMemory: a server is skipped after a login that failed with the value, never after one that worked | part start |
| openAskpass: null without a target with the field, else one server per project that close removes | part start |
| openTarget: a reconnect is never skipped by the memory of the logins; a login that gave its value says its way out | part start |
| openTarget: at a reconnect an ssh older than 8.4 still skips the target before any lookup | part start |
| openTarget: a secret that may be missing reaches open as missingSecrets at a reconnect, and at a start only when it could not be asked | part start |
| readSecrets: at a reconnect only a name of optionalAtReconnect may be missing, with its error kept | part start |
| loginMemory: at a reconnect only an ssh older than 8.4 is a problem, never an earlier login that failed | part start |
| openTarget: the memory of the ssh logins never skips a kind without passwordWay, whatever its passwordEnv | part start |
| start: a question that was not answered after the value was given has no way out line and marks no server | part start |
| start: a helper that cannot start ends the run with an error; one that arrives after the stop is closed | part start |
| doctor: a helper that cannot start is a FAIL line of that project, not the end of the run | part start |

## test/ssh-password-reconnect.test.js

| Case | Covered by |
| --- | --- |
| reconnect: the saved value opens the server again through the helper, looked up again, without BatchMode=yes | part start |
| reconnect: a changed password ends with after it got NAME and the way out; the next reconnect may try again | part start |
| reconnect: a one-time code, or a host key, ends the login with its text and the terminal is never asked | part start |
| reconnect: a stop during the login leaves no ssh behind | part start |
| reconnect: an entry without the field opens as before: BatchMode=yes, no helper | part start |
| reconnect: with an identityFile and no value, the key alone opens as before; a key that fails says why | part start |
| reconnect: without an identityFile a missing value skips the target, and no ssh starts | part start |
| reconnect: an ssh older than 8.4 skips the target, as at start | part start |

## test/ssh-password-tunnels.test.js

| Case | Covered by |
| --- | --- |
| start: two targets behind one first server with passwordEnv: one question, one login, the value remembered once | part start |
| start: a target behind a first server whose value is missing is skipped with the reason, and nothing logs in | part start |
| start: the first server of a service tunnel with an identityFile and no value, and no terminal, is tried with the key alone | part start |
| start: the first server of a service tunnel whose key is refused says the key alone was tried and the variable | part start |
| start: the first server of a service tunnel without an identityFile and no value is skipped, and a terminal that can ask still asks | part start |
| start: the tunnel of a cluster with an identityFile and no value, and no terminal, opens with the key alone; a refused key says why | part start |
| start: a port forward through a new server with an identityFile and no value, and no terminal, opens with the key alone | part start |
| ksproxy portforward: a new server with an identityFile and no value opens with the key alone, never asks, and a refused key says why | part start |
| doctor: a target behind a first server with an identityFile and no value is checked with the key alone; a refused key says why | part start |
| start: a wrong value goes to one server once, whether an ssh target, the tunnel of a cluster or a service tunnel uses it | part start |
| start: another account on the same host is another server: each is tried once with the value | part start |
| start: a right value logs in to each of the three, and never reaches kubectl | part start |
| start: a tunnel port of a cluster that something holds is said before any ssh, with the text of ksproxy portforward | part start |
| start: a key that was enough for the first server: the value is said not needed and not remembered | part start |
| start and reconnect: the tunnel of a cluster that never asked for the value opens with a note; a reconnect logs in again | part start |
| reconnect: a shared connection that answers is kept without a lookup; one that is gone is opened with the value looked up again | part start |
| start and reconnect: a port forward through a new server with passwordEnv opens with the value, and a reconnect looks it up again | part start |
| doctor: a target behind a first server with passwordEnv is checked with the value and nothing is saved; a wrong one says its way out | part start |
| ksproxy portforward: a new server with passwordEnv logs in with the value of the variable, and the variable reaches no program | part start |
| ksproxy portforward: a value that is not found is the reason, never a question; a helper that cannot start ends the run | part start |
| without the helper a route with passwordEnv opens nothing: start, doctor and ksproxy portforward say it was not looked up | part start |

## test/ssh-init-start.test.js

| Case | Covered by |
| --- | --- |
| a reviewed call sends the first entry on the command line and the reviewed command on standard input | part start |
| start: a target with init opens after its check, a failed check skips its target and closes its connection, and a call goes through init | part start |
| a reconnect runs the check again: ok gives UP, a failure SKIPPED with the reason | part start |
| doctor runs the check of init when it opens a target: FAIL with the reason, OK when it passes | part start |
| the text of the server in a failed check is cleaned in the SKIPPED line of start | part start |
| the text of the server in a failed check is cleaned in the FAIL line of doctor | part start |
| the text of the server in a failed check is cleaned in the lines of a reconnect | part start |
| a stop of start while the check of init waits ends start at once and closes the connection | part start |
| a stop of doctor while the check of init waits ends doctor at once and closes the connection | part start |
| a failed check closes the connection by its pid when the exit request does not end it | part start |

## test/identity-file-start.test.js

| Case | Covered by |
| --- | --- |
| start: an ssh target opens with the key and the settings, a missing key skips its target, nothing reaches the agent | part start |
| start: a Kubernetes tunnel opens with the key and the settings, a missing key skips its cluster | part start |
| doctor: the target with a missing key is SKIPPED, then FAIL with the reason, and the others are checked | part start |

## test/identity-file-protect.test.js

| Case | Covered by |
| --- | --- |
| secretFiles of the ssh and Kubernetes kinds give the key files; routeKeyFiles gives those of the service tunnels | parts start and inventory, and the kind local |
| knownHostsFiles: the absolute UserKnownHostsFile of options, ~/ expanded, never one with % or a relative one | parts start and inventory, and the kind local |
| the UserKnownHostsFile of options is kept from local targets in the four places | parts start and inventory, and the kind local |
| UserKnownHostsFile=/dev/null breaks nothing: the ssh target and a local target both open | parts start and inventory, and the kind local |
| otherSecretFiles takes identityFile of ssh entries and tunnel.identityFile of every kind in the other files | parts start and inventory, and the kind local |
| ksproxy check refuses a local folder that holds the key of an ssh target, a Kubernetes tunnel, a service tunnel, or another file | parts start and inventory, and the kind local |
| start skips and doctor fails a local target whose folder holds the key, with the text of a kubeconfig | parts start and inventory, and the kind local |

## test/jumps-cli.test.js

| Case | Covered by |
| --- | --- |
| check allows a command that matches a rule and shows what would be sent | part commands |
| check on a target without jumps prints only the rule | part commands |
| check refuses a command that matches no rule | part commands |
| check refuses a word that starts with "=" | part commands |

## test/jumps-start.test.js

| Case | Covered by |
| --- | --- |
| jumps are recorded, shown as a count in the opening line and kept out of AGENT.md | part start |
| agentMdText adds the line only for a target that has jumps | part start |

## test/kinds-contract.test.js

5 of its tests make no call to the kind ssh that is replayed: they are of other kinds and parts. The contract of a kind is `tests/contract.rs`.

| Case | Covered by |
| --- | --- |
| every built-in kind meets the contract | `replay`, 2 |
| the contract check refuses each kind of mistake | `replay`, 2 |
| the contract check holds a brokered kind to perform, and every other kind to command and state | `replay`, 1 |
| the opening line, the DOWN and UP texts and the session fields are today's, in today's order | `replay`, 5 |
| the kinds that write session files name ssh_config and kubeconfig, also with nothing open | `replay`, 1 |
| command gives a program, its arguments and the run options | `replay`, 1 |
| secretFilesOf collects the credential files of every kind that names them, in list order | `replay`, 2 |
| the contract check takes an optional doctor hook, and holds it to a function | `replay`, 2 |
| every kind takes block, refuses "any" there, and refuses a blocked call with blocked and no unmatched | `replay`, 7 |

## test/golden.test.js

3 of its tests make no call to the kind ssh that is replayed: they are of other kinds and parts.

| Case | Covered by |
| --- | --- |
| golden: a valid inventory that uses every field of every kind | `replay`, 6 |
| golden: the message for each broken inventory | `replay`, 47 |
| golden: the agent notes for every variant of every kind | `replay`, 5 |
| golden: the decision for a matrix of calls, with review on and off | `replay`, 87 |
| golden: the usage text, ksproxy check, ksproxy status and ksproxy list | `replay`, 33 |

## test/rules-syntax.test.js

19 of its tests make no call to the kind ssh that is replayed: they are of other kinds and parts.

| Case | Covered by |
| --- | --- |
| ssh: a regex rule and a \* word: the word * passes only where the rule names it | `replay`, 12 |
| ssh: a regex rule on a target with jumps still meets the "=" word check | `replay`, 2 |
| ssh: allow "any" is unaffected | `replay`, 1 |

## test/credentials.test.js

33 of its tests make no call to the kind ssh that is replayed: they are of other kinds and parts.

| Case | Covered by |
| --- | --- |
| every kind with a password or a token takes it from credentials, and names its source in the place of a variable | `replay`, 2 |
| kubeconfig, identityFile and clientConfig take a file, as the plain field does | `replay`, 2 |
| a whole file from another source keeps its reference in the field, is looked up as a secret, and is no file to protect | `replay`, 3 |
| the rules of the old fields hold for the keys, and their texts name the keys | `replay`, 2 |
| the old fields keep working, and each is named once with its new form | `replay`, 2 |
| a file source is a file no local target may reach, in this inventory and in every other one | `replay`, 2 |
| the web page lists the names of secrets of sources, and no file or command | `replay`, 2 |

## test/review-tools.test.js

6 of its tests make no call to the kind ssh that is replayed: they are of other kinds and parts.

| Case | Covered by |
| --- | --- |
| decideSsh and decideKube carry the checked argument list on an unmatched refusal only | `replay`, 3 |
| a command that matches a rule runs without a review | `replay`, 2 |
| an unlisted ssh command approved by the reviewer runs, and the log says who decided | `replay`, 3 |
| a reviewer refusal is a refusal, and the agent does not get the model reason | `replay`, 2 |
| only a reply with allowed exactly true approves | `replay`, 2 |
| a reviewer approval is not shown to the agent beyond the command output | `replay`, 3 |
| a target without review is never sent to the reviewer | `replay`, 2 |
| an empty allowlist on a reviewed target still goes through the reviewer | `replay`, 2 |
| shell syntax is refused before any review | `replay`, 7 |
| without an injected reviewer the real client is used and a missing socket means refused | `replay`, 2 |
| an ssh command the remote shell would read differently is never sent to the reviewer | `replay`, 21 |
| a reviewer that throws is refused as not available, audited, and says nothing about the error | `replay`, 2 |
| a review socket path that is too long is refused as not available, audited | `replay`, 2 |
| reviewWordsProblem checks every kind, and ssh for what a login shell reads | `replay`, 2 |
| reviewRoute says where a refused command goes | `replay`, 1 |

## test/tools.test.js

26 of its tests make no call to the kind ssh that is replayed: they are of other kinds and parts.

| Case | Covered by |
| --- | --- |
| ssh_exec runs an allowed command | `replay`, 2 |
| ssh_exec allows a rule with a wildcard | `replay`, 2 |
| ssh_exec refuses a command not on the list | `replay`, 1 |
| ssh_exec refuses shell syntax | `replay`, 1 |
| ssh_exec reports a non-zero exit with stderr | `replay`, 2 |
| ssh_exec times out | `replay`, 2 |
| ssh_exec on an "any" target passes the raw command | `replay`, 2 |
| ssh_exec on an "any" target still refuses a leading dash | `replay`, 1 |
| refusal text names the target | `replay`, 1 |
| a 1 MB command and a 1 MB cluster name stay small in the audit log and the result | `replay`, 1 |
| ssh_exec does not pass SSH_AUTH_SOCK to the child | `replay`, 2 |
| ssh child gets a minimal environment | `replay`, 2 |
| ssh_exec output is scrubbed of the state dir | `replay`, 2 |
| a refused call is logged with event, kind and a short reason, and the agent still gets the long one | `replay`, 1 |
| decideSsh and decideKube pass the short reason through | `replay`, 11 |
| a call whose program cannot start is logged with the spawn error | `replay`, 2 |

## test/tools-extra.test.js

11 of its tests make no call to the kind ssh that is replayed: they are of other kinds and parts.

| Case | Covered by |
| --- | --- |
| decideSsh refuses a command that is not a string, and lets other failures through | `replay`, 2 |
| output over the size limit is cut, says how much near the top, and shows its end | `replay`, 2 |
| a path that crosses the visible limit is replaced whole before the output is cut | `replay`, 2 |
| a path that straddles the visible end of a stream that reached the read limit is never shown in part | `replay`, 8 |
| output just under the visible limit after scrubbing is shown whole and not marked as cut | `replay`, 2 |
| a call whose output cannot be scrubbed is still audited as run, and the agent gets no output | `replay`, 2 |
| a view changes no other answer: an allowed call, a refusal, wrong arguments, the list and an unknown tool | `replay`, 3 |

## test/rules-at-kinds.test.js (ssh)

| Case | Covered by |
| --- | --- |
| ssh: allow[N], block[N], none, check allow[N], check, reader and any | `rules_at::allow_block_none_check_reader_and_any` |
