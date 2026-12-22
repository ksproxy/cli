# The cases of the JavaScript tests of the part ssh

`replay` is `tests/replay.rs`: every call that the JavaScript test makes to the kind, against what Node answered (`tests/cases/record.sh` records them). The number is how many different calls. What such a test asserts beyond the kind (the program that then runs, the text of a tool answer, the log) belongs to the parts agent and start.

Random calls: `tests/random/make-*.mjs` makes them with the answers of Node, a small file of each stands beside it, and `KSPROXY_RANDOM` names a folder with larger ones (`words-1.jsonl.gz`, `calls-1.jsonl.gz`, `questions-1.jsonl.gz` and so on).

Lines without a test: in `src/askpass.rs` the wait after a connection that the system could not give (no free file descriptor), and a second try of a write that the system did not take at once (an answer is far shorter than its buffer).

Rows that wait name the JavaScript file that is not ported yet. Test files that are not listed yet are of such a file.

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
| sharedMasters opens the connection of a first server with the fields given to its first open | waits for tunnel.js |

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

32 of its tests make no call to the kind ssh that is replayed: they are of other kinds and parts.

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
