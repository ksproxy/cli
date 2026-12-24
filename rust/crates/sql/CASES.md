# The cases of the JavaScript tests of the part sql

`replay` is `tests/replay.rs`: every call that the JavaScript test makes to a module of this part, against what Node answered (`tests/cases/record.sh` records them; of one function, the first 600 different calls of a test; `open`, `perform` and the doctor check are not recorded). The number is how many different calls. What a test asserts beyond these calls is named in its row.

The other tests:

- `tests/answers_*.rs`: the recorded answers of the Node version, one file for each module of `src/`.
- `tests/random_reader.rs`: the reader and the connection against Node on texts and targets made at random (`tests/random/reader.mjs`, `connection.mjs`): more than 500,000 statements for each of postgres, mysql and sqlite, more than 100,000 for each of cql, tsql and oracle, these with decisions of a target too.
- `tests/dialects.rs`: `test/sql-dialects.test.js`, the dialects cql, tsql and oracle of the reader.
- `tests/random_kinds.rs`: the kinds against Node on random entries, targets and statements (`tests/random/kinds.mjs`).
- `tests/calls_*.rs`: `open`, `perform` and the doctor check with a stand-in client program.
- `tests/choices.rs`: what a kind may choose, with a stand-in client.
- `tests/contract.rs`: `test/kind-contract.js` and the fixed texts of each kind.
- `tests/edges.rs`, `tests/reviewed.rs`: lines that no call reaches, and what a review found, each as Node answers.
- `tests/edges.rs`, `tests/reviewed.rs`: lines that no call reaches, and what a review found, each as Node answers.

No test is for Linux alone. They pass under `rust/mac-tmp.sh`, which has `/tmp` as a link, as a Mac does.



## test/sql-reader.test.js

| Case | Covered by |
| --- | --- |
| the words of a statement: lower-cased words, quoted words as written, each mark its own word | `replay`, 23 |
| every refusal of the reader, with its short text, in both dialects | `replay`, 127 |
| mysql: an open square bracket outside quotes is refused, in a statement and in a rule; postgres and sqlite read it as before | `replay`, 54 |
| the words of the mysql client at the start of a statement are left to the fixed list of the mysql kind, in any case | `replay`, 521 |
| a line of a mysql statement may not start with delimiter, which the mysql client reads in its own way | `replay`, 26; the place of the refusal: `tests/reviewed.rs` |
| the reader never throws anything but AllowError, and gives words that are non-empty strings | `replay`, 1200 |
| a rule is split by the same reader: * one word, \* the SQL star, ... the rest and only last | `replay`, 14 |
| a rule matches the lower-cased words: the SQL star, one word, the rest, brackets and regex | `replay`, 60 |
| a * hole in a SQL rule matches one value: a number or one single-quoted string, never a name | `replay`, 170 |
| a hole next to rule words that look like part of a number takes the longest number, so it never allows more | `replay`, 13 |
| a sign belongs to a number only after a punctuation mark that is not a closing bracket, or at the start | `replay`, 17 |
| the bare star warning, and the warnings of an allow list by index | `replay`, 8 |
| a * hole where only a name can stand gets a warning, as it can never match | `replay`, 3 |
| a regex rule that can match more than one word gets a warning: a wide part repeated with no upper bound, a [^...] that keeps the quote | `replay`, 49 |
| the helpers of the fixed refusals: plainName, calledFunction, headWords and pairsAt | `replay`, 40 |
| the words of a sqlite statement: every quote form, a name in square brackets and a blob literal | `replay`, 19 |
| every refusal of the reader in sqlite, with its short text | `replay`, 100 |
| the sqlite reader never throws anything but AllowError, and lets no parameter mark or client end line through | `replay`, 1200 |
| a sqlite rule: every rule form, a star that takes a blob, and the warnings | `replay`, 86 |
| plainName and calledFunction read a sqlite name in square brackets, which has no escape | `replay`, 16 |
| sqlite: a single-quoted text where sqlite reads a name, or refuses it, is refused; where it reads a value, it is kept | `replay`, 411 |
| sqlite: a rule with a star where a name stands never matches, as the reader refuses the quoted text there | `replay`, 10 |
| sqlite: a star in the arguments of a virtual table gets its own warning, as the module reads them its own way | `replay`, 9 |
| sqlite: a rule that holds a single-quoted text where sqlite reads a name gets a warning, as it can never match | `replay`, 4 |

## test/sql-dialects.test.js

The tests are those of `tests/dialects.rs`, where no other file is named.

| Case | Covered by |
| --- | --- |
| cql, tsql, oracle: the texts of the fixture, 200 or more, give the words or the refusal written there | `tests/answers_sql.rs`: `the_reader_answers_as_node`; their places: `random_reader` |
| the new dialects never throw anything but AllowError, and their words hold every character of the text but blanks | `random_reader`; `tests/answers_sql.rs` |
| cql: the texts of its refusals, with their place | `cql_the_texts_of_its_refusals_with_their_place` |
| cql, tsql and oracle: a statement is one line, inside a quoted text too | `a_statement_of_the_new_dialects_is_one_line_inside_a_quoted_text_too` |
| cql: CQLSH_LINE_WORDS holds the words that cqlsh takes as its own command, and the reader gives them as words | `cql_the_words_that_cqlsh_takes_as_its_own_command` |
| cql: a * takes one text, number, blob or uuid, never a name | `cql_a_star_takes_one_text_number_blob_or_uuid_never_a_name` |
| cql: the warnings of a pattern know its quotes, $$ too, its uuids and its numbers | `cql_the_warnings_of_a_pattern_know_its_quotes_its_uuids_and_its_numbers` |
| a backslash in a quoted text is a plain character in the new dialects, and refused outside one | `a_backslash_in_a_quoted_text_is_a_plain_character_in_the_new_dialects` |
| tsql: the texts of its refusals, with their place | `tsql_the_texts_of_its_refusals_with_their_place` |
| tsql: a * takes one text, N'...' too, or one number, never a name or a variable | `tsql_a_star_takes_one_text_or_one_number_never_a_name_or_a_variable` |
| tsql: the warnings of a pattern know its quotes, ]] in a name too, and its numbers | `tsql_the_warnings_of_a_pattern_know_its_quotes_and_its_numbers` |
| tsqlStatementsAt: every word that begins a statement, at any place outside quotes, as T-SQL needs no ; before it | `tsql_every_word_that_begins_a_statement_is_found_at_any_place_outside_quotes` |
| cql: a batch that starts with BEGIN ends with APPLY BATCH, else cqlsh waits for the rest and runs nothing | `cql_a_batch_that_starts_with_begin_ends_with_apply_batch` |
| tsql: SQLCMD_COMMANDS holds the first words of each command of sqlcmd, as the reader gives them | `tsql_the_first_words_of_each_command_of_sqlcmd` |
| oracle: the texts of its refusals, with their place | `oracle_the_texts_of_its_refusals_with_their_place` |
| oracle: a PL/SQL block is refused, as sqlplus runs one only after a line of its own with "/" | `oracle_a_block_of_plsql_is_refused` |
| oracle: a * takes one text, N'...' too, or one number, never a name | `oracle_a_star_takes_one_text_or_one_number_never_a_name` |
| oracle: the warnings of a pattern know its quotes and its numbers | `oracle_the_warnings_of_a_pattern_know_its_quotes_and_its_numbers` |
| oracle: ORACLE_SERVER_STARTS and ORACLE_LINE_BYTES, which the kind needs for sqlplus | `oracle_the_statements_that_sqlplus_sends_to_the_server_and_its_longest_line` |
| forUpdateAt and inlineRoutineAt: a lock of rows, and a function or procedure written after WITH, at any place outside quotes | `oracle_a_lock_of_rows_an_inline_routine_and_a_step_of_a_sequence_are_found` |
| tsqlStatementsAt: the FETCH of a page is no statement, the FETCH of a cursor is one | `tsql_the_fetch_of_a_page_is_no_statement_the_fetch_of_a_cursor_is_one`; the other texts: `answers_sql` |
| tsqlStatementsAt: NEXT VALUE FOR moves a sequence, at any place outside quotes | `tsql_a_step_of_a_sequence_and_the_statements_of_two_words`; the other texts: `answers_sql` |
| firstInBrackets: the first word that is no open bracket, for a kind that lets only some first words read | `the_first_word_that_is_no_open_bracket` |
| sequenceNextAt: each NEXTVAL of a sequence of oracle, right after a ".", also in double quotes | `oracle_a_lock_of_rows_an_inline_routine_and_a_step_of_a_sequence_are_found`; the other texts: `answers_sql` |
| tsqlStatementsAt: a statement that only two words show, as the first of them also stands in an expression or is a plain name | `tsql_a_step_of_a_sequence_and_the_statements_of_two_words`; the other texts: `answers_sql` |

## test/sql-block.test.js

| Case | Covered by |
| --- | --- |
| validate: block is a list of rules on the target, [] when left out; a rule the reader refuses is an inventory error | `replay`, 185 |
| matchStatementRule: the plain matcher of a word rule, which matches exactly when the allow matcher matches | `replay`, 357 |
| block wins: over a matching rule, a rule that names a word, a write on a read-write target, and review; never reviewed | `replay`, 255 |
| order: the reader, the one line of a sqlite dot command and the guard of a sqlite file come before the block list | `replay`, 42 |
| a slow regex block rule counts as matching, and so does a regex block rule on a statement longer than 1000 characters | `replay`, 68 |
| only narrower: without block, or with [], every decision, warning and note is as before; with it, blocked or the same | `replay`, 4221 |
| only narrower: the rule ... blocks every statement that the reader reads, whatever allow holds | `replay`, 188 |
| the notes for the agent: one line after the allowed statements, only for a list that is not empty | `replay`, 33 |
| the warnings: a slow block rule, a block word rule that can never match, and an allow rule that a block rule makes dead | `replay`, 413 |
| the capitals warning: a regex block rule with DELETE in capitals blocks nothing bare, and start and check warn | `replay`, 124 |
| patternCapitals: a capital letter written outside a quoted part and outside a (?i: group, as a literal or in a class that leaves out its small letter | `replay`, 148 |
| the warning for a name that starts with digits and letters: a regex block rule that writes it without quotes, at start and check | `replay`, 166 |
| patternNumberName: what the reader refuses as a number that touches a word, written as plain characters outside a quoted part | `replay`, 285 |
| statementTokens: the words of a word rule with * as a value, which only another * covers; null for a regex rule | `replay`, 3 |
| the dead-rule warning is never untrue: every statement of up to 4 words that the allow rule matches, the block rule blocks | `replay`, 3000 |
| blockedStatement: null without a list, the refusal of the first rule that matches, a regex rule on the words joined by spaces | `replay`, 5 |
| forms: a statement inside another, or a function that changes data, is not seen by a rule for its first word | `replay`, 137 |
| forms: a quoted name against a bare one, a name with its schema, and the letter case of a name | `replay`, 213 |
| forms: a comment is refused by the reader before any rule; white space between words is not seen at all | `replay`, 69 |
| forms: * is one value, never a name, a keyword or a bracket; to block whatever follows, end the rule with ... | `replay`, 364 |
| forms: an optional or extra word, a list of names, a statement inside another; what regex(.*orders.*) blocks | `replay`, 260 |
| forms: a regex block rule refuses every statement longer than 1000 characters, such as a long insert; a word rule does not | `replay`, 66 |
| forms of the words: no empty word, a space only inside a quoted word, letter case and wide characters inside one | `replay`, 146 |
| forms that only one dialect has: a row that REPLACE deletes, a blob value, the comments of mysql | `replay`, 79 |
| the example of each page: it is a valid entry, and the statements it names are blocked or allowed as the page says | `replay`, 121 |
| the cover warning of the pages: the same words, or the first words and ...; a block * blocks a value but warns only for a * | `replay`, 38 |

## test/sql-named.test.js

| Case | Covered by |
| --- | --- |
| matchSqlWords: the words that a literal rule word took are named, not those of * or ... | `replay`, 25 |
| namedStatementWords: a regex rule names a word only through matchNamed | `replay`, 7 |
| judgeFindings: the first finding with a word that is not named is the refusal; with nothing named the first one | `replay`, 6 |
| never wider: postgres and mysql refuse every fixed refusal under rules that name none of its words | `replay`, 3614 |
| never wider: sqlite refuses every fixed refusal under rules that name none of its words, and keeps -safe | `replay`, 810 |
| a named word in one place does not name the same word in another place | `replay`, 44 |
| postgres: a rule that writes the word out passes the fixed list that tests it | `replay`, 132 |
| mysql: the client words and the fixed lists open by name; LOAD DATA LOCAL lets the client read a file only for that call | `replay`, 91 |
| mysql: --local-infile=1 only in the run of a call whose decision says so | `replay`, 3 |
| sqlite: a named word passes its list, and only such a call runs without -safe | `replay`, 187 |
| read-only stays: a write rule on a read-only target is refused with what it needs, and warned at load | `replay`, 152 |
| mysql: a statement that starts with a client word is one line, whatever the rules say | `replay`, 222 |
| mysql: a client word on a later line of another statement is judged as before, for every word of the client, but delimiter at the start of a line is refused | `replay`, 2060 |
| sqlite: a dot command is one line, so neither SQL on a second line nor read-only nor -safe is passed by its rule | `replay`, 119 |
| ways: two words that a list tests together pass only when one alternative writes both | `replay`, 53 |
| ways: a later way that names the word allows, and the second lock follows that way | `replay`, 30 |

## test/sql-numbers.test.js

| Case | Covered by |
| --- | --- |
| each text in which a server ends a number and reads a keyword is refused, in all the forms of a number and places | `replay`, 600 |
| a "." that ends a number with "_" touches no word: MySQL reads a name, a "." and a name | `replay`, 4 |
| the refusal says what to write, with the quotes of the dialect, and shows at most 20 characters of the number and of the word | `replay`, 47 |
| whole numbers, one letter after a number, and names with digits are read as before | `replay`, 676 |
| a number with a "." that ends in an unfinished exponent is refused: MySQL, and older MariaDB servers, drop it and read on | `replay`, 21 |
| a letter after a number is no prefix of a quoted text either | `replay`, 24 |
| sqlite: the number of a parameter ends before the letters after it, so they are refused too | `replay`, 2 |
| a word that a number hid from the fixed refusals, read-only and the block list is refused by the reader, whatever the rules say | `replay`, 1527 |
| a rule of the inventory with a number that touches a word is an error that names the rule; numbers beside * and ... are not | `replay`, 53 |
| SET STATEMENT: a for that is the name of a variable or a column is not the FOR that ends the settings | `replay`, 89 |
| SET STATEMENT: a for that starts a name with a "." is not the FOR that ends the settings either, whatever follows it | `replay`, 1439 |
| SET STATEMENT: the statement after FOR begins with a word of letters or with "(", as every statement does, else the FOR is none | `replay`, 322 |
| CREATE: an as that is the host of a DEFINER is not the AS that ends the kind of the object | `replay`, 69 |
| CREATE and ALTER: the empty brackets of a DEFINER = CURRENT_USER() do not end the part that names the kind of the object | `replay`, 3647 |
| headWords: no other bracket is passed over, so every other statement keeps the words it had | `replay`, 44 |
| a statement of the longest length is read in one pass, whatever its numbers | `replay`, 66 |

## test/sql-service-choices.test.js

| Case | Covered by |
| --- | --- |
| a kind asks its own question at open and reads the server in the whole answer | `choices` `a_kind_asks_its_own_question_at_open_and_reads_the_whole_answer` |
| without its own question a kind asks select version() and reads the second line | `choices` `without_its_own_question_a_kind_asks_select_version_and_reads_the_second_line` |
| a kind names the field of the database and checks its value | `choices` `a_kind_names_the_field_of_the_database_and_checks_its_value` |
| the field of the database is in the address of a user from a variable | `choices` `a_kind_names_the_field_of_the_database_and_checks_its_value` |
| a name of the database that holds the word certificate is no TLS failure | `choices` `a_name_of_the_database_that_holds_the_word_certificate_is_no_tls_failure` |
| a kind with no connection string takes no uriEnv | `choices` `a_kind_with_no_connection_string_takes_no_uri_env` |
| a kind chooses the values of tls and the default with and without a caFile | `choices` `a_kind_chooses_the_values_of_tls_and_the_default_with_and_without_a_ca_file` |
| a kind with no tunnelProblem takes verify through a tunnel, and its invocation has the real host | the trait default `tunnel_problem` is None; `the_statement_and_the_login_go_on_the_standard_input_and_private_files_are_in_the_folder_of_the_call` |
| the statement and the login go on the standard input, and private files are in the folder of the call | `choices` `the_statement_and_the_login_go_on_the_standard_input_and_private_files_are_in_the_folder_of_the_call` |
| the doctor check gets the same standard input and files as a call | `choices` `the_doctor_check_gets_the_same_input_and_files_and_asks_the_query_of_the_kind` |
| the doctor check asks the query of the kind, and select 1 without one | `choices` `the_doctor_check_gets_the_same_input_and_files_and_asks_the_query_of_the_kind` |
| the way out of a TLS failure names only the modes of the kind | `choices` `the_way_out_of_a_tls_failure_names_only_the_modes_of_the_kind` |
| open and the doctor check give the way out with the modes of the kind | `choices` `open_and_the_doctor_check_give_the_way_out_with_the_modes_of_the_kind` |
| a kind says whether a finished run passed, on what the client printed | `choices` `a_kind_says_whether_a_finished_run_passed_and_cleans_the_output` |
| a kind cleans the output before it is shown | `choices` `a_kind_says_whether_a_finished_run_passed_and_cleans_the_output` |
| a run that did not finish is not judged, and its output is cleaned all the same | `choices` `a_run_that_did_not_finish_is_not_judged_and_its_output_is_cleaned_all_the_same` |
| the question at open and the doctor check get the verdict of the kind | `choices` `the_question_at_open_and_the_doctor_check_get_the_verdict_of_the_kind` |
| the password as the script and the files write it is among the hidden forms | `choices` `the_password_as_the_script_and_the_files_write_it_is_among_the_hidden_forms` |
| a kind gives the client variables that point into the folder of the program, also behind a link | `choices` `a_kind_gives_the_client_variables_that_point_into_the_folder_of_the_program_also_behind_a_link` |
| a program that is gone leaves the folder of its path, and the call says it could not start | `choices` `a_run_that_did_not_finish_is_not_judged_and_its_output_is_cleaned_all_the_same` |
| a kind whose server has no read-only setting does not say that the statement runs in a read-only transaction | `choices` `a_kind_whose_server_has_no_read_only_setting_does_not_name_a_read_only_transaction` |
| cassandra, mssql and oracle take user and password in credentials, and no uri | `base` credentials (done by the trunk) |
| cqlshBin, sqlcmdBin and sqlplusBin: the override for tests, else the client name | `base::paths` (done by the trunk) |
| a kind may check the user name its own way, in the entry and in a variable; without the choice the check of today holds | `choices` `a_kind_may_check_the_user_name_its_own_way_in_the_entry_and_in_a_variable` |
| a kind says which text of a failed run is its error, at open and in the doctor check | `choices` `a_kind_says_which_text_of_a_failed_run_is_its_error` |
| a tls that an entry cannot write, off, names no TLS failure | `choices` `a_tls_that_an_entry_cannot_write_off_names_no_tls_failure` |
| a kind says what writes on a read-only target, in the decision and in the warnings of its rules | `choices` `a_kind_says_what_writes_on_a_read_only_target` |
| a kind gives the line of the agent notes about the text of a statement | `choices` `a_kind_gives_the_line_of_the_agent_notes_about_the_text_of_a_statement` |
| a kind names a failure of its own, at open and in the doctor check, also with no TLS | `choices` `a_kind_names_a_failure_of_its_own_at_open_and_in_the_doctor_check_also_with_no_tls` |
| a kind asks more at open and keeps the answer on the entry and its record, where decide finds it; a reconnect asks again | `choices` `a_kind_asks_more_at_open_and_keeps_the_answer_on_the_entry_and_its_record` |
| what a kind asks at open gives a failed result when it cannot run, and nothing is asked for a skipped target | `choices` `what_a_kind_asks_at_open_cannot_run_and_nothing_is_asked_for_a_skipped_target` |
| without the choice nothing is asked or kept | `choices` `a_kind_asks_more_at_open_and_keeps_the_answer_on_the_entry_and_its_record` |

## test/sql-kinds.test.js

| Case | Covered by |
| --- | --- |
| postgres and mysql are brokered kinds appended to the list and meet the contract | `replay`, 11 |
| psqlBin and mysqlBin: the override for tests, else the client name | `ksp-base` (`paths`); the overrides are what `tests/calls_*.rs` run |
| an entry is validated into a target, with read-only on, the default port and the default client | `replay`, 25 |
| every mistake in an entry is an inventory error; no value can become an option of the client | `replay`, 115 |
| the fixed refusals win over rules that name none of their words, in read-only and read-write mode | `replay`, 3299 |
| what the fixed refusals leave to the rules | `replay`, 440 |
| read-only is on unless the target says readOnly false: the writing first words, and a with or explain that holds one | `replay`, 804 |
| mysql: SET STATEMENT ... FOR runs the statement after FOR, which the fixed refusals and read-only judge as a statement of its own | `replay`, 295 |
| a read-only target refuses what takes or sets a value of a sequence, which TiDB and Vitess write all the same; reading one passes | `replay`, 419 |
| decide: the reader first, then the rules; an unlisted statement carries its words for the reviewer | `replay`, 101 |
| the client is called with fixed options, the statement as one argument and the password only in its environment | `replay`, 21 |
| mysql: the server stops a statement at the time limit too, by the name its version takes; an unknown server gets none | `replay`, 58 |
| the opening line, the secrets, open, the record and the notes | `replay`, 71 |
| the tools are listed when the inventory holds a target of their kind, and AGENT.md lists them for a session | `replay`, 8 |
| tls: prefer by default for every host, verify when the entry names a caFile; caFile: a path that only verify uses | `replay`, 101 |
| the TLS settings of each client and mode; the statement stays the one argument the agent gives | `replay`, 15 |
| tlsFailure: the fixed reason and way out for each TLS failure of the real clients, and null for any other | `replay`, 32 |
| tlsFailure: the names of the target are taken out of the text first, so only the client's own words can match | `replay`, 13 |
| open: prefer checks no TLS, and mysql only learns its client family; verify and require learn it and connect once with select 1 | `replay`, 25 |
| open asks the server for its version once; a read-only target on a server that does not hold read-only gets a warning | `replay`, 59 |
| prefer: a call and the session record keep the family that open learned, and the MariaDB client gets TLS without a check | `replay`, 4 |
| open: a TLS failure skips the target with a fixed reason and says the way out; any other failure, or a stop, opens it | `replay`, 70 |
| the check at open runs select version() with the settings of a call, and the password only in the environment | `replay`, 6 |
| postgres: a pooler that refuses the startup options gets the question again without them, and every call of the open target goes without them | `replay`, 7 |
| postgres: no other failure leads to a second try, and the second try is the TLS check when it is the one that answers | `replay`, 8 |
| secretFiles: the CA file of each target, so that no local target can reach it; raw entries of another file too | `replay`, 8 |

## test/sql-session.test.js

| Case | Covered by |
| --- | --- |
| a session with postgres and mysql targets: the exact call, every fixed refusal before any start, limits, notes, no secret anywhere | `replay`, 3123 |
| an unlisted statement goes to the reviewer; a fixed refusal never does; a client that is missing skips the target | `replay`, 77 |
| ksproxy check: the warning for a bare star, the verdict, the fixed refusals and the reviewer note | `replay`, 108 |
| block: a blocked statement stops in a call of a session and in ksproxy check, never starts a client and never reaches the reviewer | `replay`, 78 |
| a TLS check that fails skips the target at start and fails it in doctor, with the reason and the way out; local targets cannot reach caFile | `replay`, 119 |
| a server that takes read-only and writes all the same: start and doctor warn the owner, the agent never sees it | `replay`, 79 |

## test/sql-env-open.test.js

| Case | Covered by |
| --- | --- |
| a pooler that refuses the startup options: a target from uriEnv or userEnv is asked again at open, and its calls and doctor go without them; every run gets the login options of the string | `replay`, 11 |
| the server that open learned sets the time limit of a call, and one that does not hold read-only is warned of before the note on the string | `replay`, 26 |
| start and doctor: a target from uriEnv and one from userEnv open through the pooler and answer; the screen names no server, user or database | `replay`, 45 |

## test/sql-uri-env.test.js

| Case | Covered by |
| --- | --- |
| validate: uriEnv in place of host and port; user and database may be left out; tls is remembered as named or not | `replay`, 47 |
| ksproxy check reports a mistake of uriEnv | `replay`, 1 |
| the kinds meet the contract with a uriEnv entry; secrets names uriEnv first, without nulls; the user is shown only from userEnv | `replay`, 13 |
| the opening line names the variable of the string, never a part of it | `replay`, 10 |
| connectionOf: host, port, database, user and password from the string; the target itself is not changed | `replay`, 16 |
| connectionOf: a driver after a "+" from the list, never another one; jdbc: strings with the login in the options | `replay`, 24 |
| connectionOf: a missing part needs the entry; an empty password counts as none | `replay`, 22 |
| connectionOf: the entry wins for a part it names, and the string's own part is checked all the same | `replay`, 18 |
| connectionOf: each refused string gives its text, which holds no piece of the string | `replay`, 29 |
| connectionOf: localhost from a string on mysql is refused without a tunnel, since the mysql client would use the local socket; through a tunnel, on postgres and as a written host it is kept | `replay`, 33 |
| TLS: what the string asks for against the tls of an entry that does not name it, with and without a tunnel | `replay`, 60 |
| TLS: an entry that names tls wins, also a weaker one; every TLS option is then named as not used | `replay`, 122 |
| connectionOf: options that are not used give a note; TLS options are not used when the entry names tls | `replay`, 18 |
| channel_binding: require is kept on postgres as channelBinding; prefer and disable are not used; on mysql it is not used | `replay`, 16 |
| require_auth: a list of known methods is kept on postgres as requireAuth and reaches psql as PGREQUIREAUTH; any other value is refused | `replay`, 37 |
| gssencmode: require is refused on postgres with a text that holds no part of the string; any other value is not used | `replay`, 21 |
| the filled target gives the client what a written entry with the same parts gives, byte for byte | `replay`, 19 |
| hiddenForms: the password of the string as written and decoded, the whole string and their printed forms, and the forms of passwordEnv | `replay`, 17 |
| tunnelTo: the host and port of the string, from the secrets; the text of a broken string; a target of today as before | `replay`, 16 |
| certificateWayOut names the variable of the string, never its host | `replay`, 12 |
| open: a refused string skips the target before any client runs; a good one opens with the note of unused options | `replay`, 16 |
| open: TLS of the string with both mysql clients, with and without a tunnel; the text of tunnelTo names the tunnel | `replay`, 21 |
| open: the note of unused options comes after the notes of the kind, and a failed open has none | `replay`, 6 |
| perform and doctor: the client gets the parts of the string, the password only in its environment; perform throws a fixed error | `replay`, 12 |
| doctor: the check of the kind hides the hidden parts of the string as well as the secrets | `replay`, 6 |
| doctor: the check of the kind hides the user of the string too, on postgres and mysql; not a user that the entry names | `replay`, 15 |
| start: the string from a variable and from a command reaches the client; no part of it is in a record, and the password in no output | `replay`, 56 |
| start: the Neon form, a jdbc password option and a short password: hidden in every answer and in no record; the short one is warned of | `replay`, 69 |
| start: each refused string skips its target with its text, and no piece of it is in any text | `replay`, 61 |
| start: a reconnect reads the string again, and the new server is used from then on; another server is said once, compared with the last one used | `replay`, 42 |
| start: a mysql target whose string names another server at a reconnect gets the line once | `replay`, 20 |
| ksproxy doctor: a target with a string passes, and nothing of the string is on the screen | `replay`, 12 |
| start: a target with a string behind a tunnel: the tunnel goes to the host and port of the string, and the client gets the tunnel | `replay`, 103 |
| start, a reconnect and doctor: a target with a string and a portforward opens when the string names the server of "to", and no text shows another one | `replay`, 62 |

## test/sql-user-env.test.js

| Case | Covered by |
| --- | --- |
| validate: userEnv in place of user, never both; one of them is needed; the same variable twice is refused | `replay`, 64 |
| ksproxy check reports a mistake of userEnv | `replay`, 1 |
| the kinds still meet the contract with a userEnv entry; secrets, users and shownSecrets name userEnv | `replay`, 17 |
| a short user name from a variable is read as a secret like any other | `replay`, 3 |
| a short user and an equal short password: only the password is named as short | `replay`, 4 |
| the opening line names the variable, never its value | `replay`, 10 |
| connectionOf: the user from its variable, checked as a written user; the text never holds the value | `replay`, 24 |
| an entry of today gives the client the same arguments, byte for byte | `replay`, 18 |
| open: a user that fails its check skips the target before anything runs, and the text holds no value | `replay`, 11 |
| perform and doctor give the client the user from its variable; perform throws a fixed error when it cannot | `replay`, 14 |
| start: the user from a variable reaches the client and the agent, never the records; the variable is not passed on | `replay`, 43 |
| start: a user name that is part of other words stays visible; a password equal to the user stays hidden | `replay`, 34 |
| start: a user from a command and a user from the store | `replay`, 34 |
| start: a user with a space or a leading dash skips the target, and its value is in no text | `replay`, 17 |
| ksproxy doctor hides the user from its variable on the owner's screen | `replay`, 10 |
| a call to a local mcp server still works beside a target with a shown user | `replay`, 22 |

## test/sql-tunnel.test.js

| Case | Covered by |
| --- | --- |
| tunnelTo: the target's own host and port, the default port of the kind, an IPv6 host in brackets | `replay`, 13 |
| the inventory: a route on postgres always validates; on mysql verify is refused with a way out, also the verify of a caFile | `replay`, 27 |
| psqlInvocation: without a tunnel it is what it was; with one only the port and PGHOSTADDR differ, and --host stays the real name | `replay`, 7 |
| mysqlInvocation: without a tunnel it is what it was; with one the client gets --host=127.0.0.1, the tunnel port and --protocol=TCP | `replay`, 7 |
| doctor on an entry without extras (the trial before open) finds the program and the family itself | `replay`, 8 |
| doctor on an entry without extras: a program that is missing, a family that cannot be learned, and the MariaDB client with require | `replay`, 10 |
| the trial through a tunnel names a TLS failure as open does: the fixed reason and the way out | `replay`, 14 |
| open and perform: the TLS check and a call get the tunnel; without one nothing changes | `replay`, 8 |
| a real start: postgres and mysql targets behind a tunnel open (trial, then open); a call gets the tunnel; nothing of the route or the port is shown | `replay`, 106 |
| a real doctor: tunnelled postgres and mysql targets pass, through the same open path | `replay`, 54 |
| a real doctor: a TLS failure through a tunnel is named as without one, once, with its way out before SKIPPED and FAIL | `replay`, 43 |
| the extra CAs through a tunnel: the trial, the TLS check of open and a call of a postgres verify target get the bundle, in start and in doctor | `replay`, 32 |

## test/sqlite-kind.test.js

| Case | Covered by |
| --- | --- |
| sqlite is a brokered kind without a flag, right after mysql, that meets the contract with an entry of the test | `replay`, 4 |
| sqlite has no sample: ksproxy init writes nothing for it, and the contract asks a test for an entry | `tests/contract.rs` |
| inventory: a valid entry is normalised, and every refusal has its text | `replay`, 51 |
| inventory: a file on a server is read-only; the route is kept beside the target, never in it | `replay`, 14 |
| decide: the rule allows a plain statement, and the reader refuses what it cannot judge | `replay`, 59 |
| decide: a line that starts with a dot is refused, on any line, after blanks too | `replay`, 81 |
| decide: ATTACH, DETACH, VACUUM, a PRAGMA with a value and the file functions are refused before the rules | `replay`, 322 |
| decide: the list of names refused wherever they stand, with their short texts | `replay`, 776 |
| decide: fsdir and zipfile read files through their hidden columns, with no brackets, and are refused in every form | `replay`, 169 |
| decide: bytecode and tables_used prepare SQL given as text, as calls and as tables, and are refused | `replay`, 87 |
| decide: pragma_optimize, which ran ANALYZE from a select, is refused on read-only and read-write targets | `replay`, 142 |
| decide: a call of optimize writes a full-text index from a select, so a read-only target refuses it | `replay`, 88 |
| decide: the names judged on the sqlite3 clients of this machine, one test each | `replay`, 193 |
| decide: a file here is checked again on every call, so a file swapped for a link to a protected path is refused | `replay`, 31 |
| forCheck: ksproxy check marks a file on a server onServer, and gives a file here the protected list that start gives | `replay`, 19 |
| perform and probe on this machine guard the file once more, right before sqlite3 runs | `replay`, 7 |
| decide: a rule with a star where a name stands never lets a single-quoted name through | `replay`, 112 |
| decide: the fixed refusals come in their order, and before read-only | `replay`, 72 |
| decide: a read-only target refuses every write, REPLACE and UPSERT included; a read-write one leaves it to the rules | `replay`, 216 |
| the arguments: fixed words, -readonly for a read-only target, then the file; on a server sqlite3 first | `replay`, 11 |
| perform on this machine: the statement goes on standard input only, exactly as written, in an empty folder with HOME in it | `replay`, 10 |
| perform on this machine: the exit code, both streams, the output limit and the time limit | `replay`, 5 |
| perform on a server: the kind's words through tunnel.run, the statement as its input only | `replay`, 5 |
| perform on a server: a run that the time limit stopped reports the time limit and no stderr | `replay`, 5 |
| versionProblem: 3.37 or later, else the text with the version found | `tests/calls_sqlite.rs` `open_checks_the_file_and_the_version` and the server test; `tests/edges.rs` |
| open on this machine: the program, then sqlite3 -init /dev/null --version, which must give 3.37 or later | `replay`, 4 |
| open on this machine: a file that is, or lies inside, a protected path is refused with the local guard's text, and nothing runs | `replay`, 41 |
| open on a server: nothing runs here and no guard of this machine applies: the trial checked the server | `replay`, 4 |
| doctor on this machine: select 1 through the program open found | `replay`, 4 |
| doctor on a server, also the trial: sqlite3 -init /dev/null --version, then select 1, both through tunnel.run | `replay`, 4 |
| probe: select 1 on this machine or on the server; anything but exit code 0 is down | `replay`, 11 |
| the session: record, opening line, rule warnings, the tool and the agent notes | `replay`, 54 |

## test/sqlite-start.test.js

| Case | Covered by |
| --- | --- |
| start opens a file here and a file on a server; each call gives the statement to sqlite3 on its standard input only | `replay`, 77 |
| block: a blocked statement stops in a call here and on a server and in ksproxy check, and sqlite3 never runs for it | `replay`, 88 |
| start: a file here swapped for a link to a protected path after start is refused at the next call, and nothing runs | `replay`, 43 |
| start: the health check says why the guard refuses a file here in the DOWN line, and UP once the file is plain again | `replay`, 39 |
| start: a call on the server that the time limit stops says so first, with no stderr, and its run ends | `replay`, 43 |
| start skips a server without sqlite3, a server with an old one, and a file of this machine inside the state folder | `replay`, 42 |
| doctor checks each sqlite target as start opens it, and says why one fails | `replay`, 49 |

## test/sqlite-extra-ca.test.js

| Case | Covered by |
| --- | --- |
| start: a sqlite file that is, links to or holds an extra CA file of the inventory or of --extra-ca-file is refused; a later swap too | `replay`, 66 |
| doctor: the same files FAIL with the guard text, the plain file is OK | `replay`, 55 |
| check: a file here gets the guard of start, a file on a server none, as start runs it there | `replay`, 77 |
| the guard list holds kubeconfig, caFile and extra CA paths alike, and fileProblem refuses each | `replay`, 26 |

## test/trust-sql.test.js

| Case | Covered by |
| --- | --- |
| writeBundle writes the CAs of before, the system ones, then the extra ones, mode 0600; without a result nothing; removeBundle never throws | not this part: `src/trust.js` |
| psqlInvocation and mysqlInvocation take the bundle only where no caFile is named; nothing else changes | `replay`, 15 |
| the opening line and the way out of a certificate that did not verify name the extra CAs only for a target that uses them | `replay`, 29 |
| open: only a verify target without a caFile checks TLS with the bundle and keeps it; the others are what they were | `replay`, 24; `calls_postgres::only_a_verify_target_without_a_ca_file_opens_with_the_bundle_and_keeps_it`, `calls_mysql::mysql_opens_a_verify_target_with_the_bundle_keeps_it_and_the_trial_takes_that_of_the_context` |
| perform and doctor: the bundle that open kept, or for the trial before open the bundle of the context | `replay`, 14; `calls_postgres::a_call_and_the_check_use_the_bundle_that_open_kept_and_the_trial_that_of_the_context`, the mysql test above |
| start writes the bundle before the targets open, mode 0600, uses it only for verify without a caFile, and removes it when it stops | part start: `start_writes_the_bundle_before_the_targets_open_and_removes_it_when_it_stops` (start/tests/kinds_sql_trust.rs) |
| a start that ends before READY removes the bundle too; a certificate that does not verify says the way out with the extra CAs | part start: `a_start_that_ends_before_ready_removes_the_bundle_too` (start/tests/kinds_sql_trust.rs) |
| start --all writes one bundle in the session folder of each project, and removes each when it stops | part start: `start_of_several_projects_writes_one_bundle_for_each_and_removes_each` (start/tests/kinds_sql_trust.rs) |
| doctor writes the bundle in its temporary folder before the targets open, uses it as start does, and removes it at the end | part commands: `doctor_writes_the_bundle_in_its_own_folder_uses_it_as_start_does_and_removes_it` (commands/tests/cli/doctor.rs) |

## test/kinds-contract.test.js

| Case | Covered by |
| --- | --- |
| every built-in kind meets the contract | `replay`, 14 |
| the built-in kinds between them use and leave out each optional function | the list of kinds is the program crate; `tests/contract.rs` checks the three SQL kinds |
| the contract check refuses each kind of mistake | a test of the JavaScript check itself; the trait gives these rules by its types |
| the contract check holds a kind whose call is an object to its audit functions | a test of the JavaScript check itself; the trait gives these rules by its types |
| the contract check holds a brokered kind to perform, and every other kind to command and state | a test of the JavaScript check itself; the trait gives these rules by its types |
| the opening line, the DOWN and UP texts and the session fields are today's, in today's order | `replay` of the other files and `tests/answers_*.rs` hold these texts and fields for the three kinds |
| the kinds that write session files name ssh_config and kubeconfig, also with nothing open | the SQL kinds write none (`tests/contract.rs` leaves the default) |
| command gives a program, its arguments and the run options | the kind `command`, another part; a brokered kind has `perform` |
| secretFilesOf collects the credential files of every kind that names them, in list order | `secretFiles`: `tests/answers_*.rs`; the list is the core |
| the list holds the kinds in their fixed order | the program crate |
| the sample inventory holds the sample of every kind that has one, in list order | `tests/contract.rs` (each sample); the order is the program crate |
| the lookups return the kind for each of its names and undefined for an unknown name | `ksp-base` `Kinds` |
| the contract check takes an optional doctor hook, and holds it to a function | a test of the JavaScript check itself; the trait gives these rules by its types |
| every kind takes block, refuses "any" there, and refuses a blocked call with blocked and no unmatched | `replay`, 54 |

## test/cassandra-kind.test.js

| Case | Covered by |
| --- | --- |
| names, port, tls values, no database or uriEnv | `calls_cassandra::the_names_of_the_kind_and_its_entry` |
| keyspace optional, the opening line, the agent notes | `calls_cassandra`: `a_keyspace_is_optional`, `the_opening_line_names_tls_only_where_the_target_has_it`, `the_notes_for_the_agent` |
| a call: options, stdin, the credentials file, one ";", tunnel, failed statement | `calls_cassandra`: `a_call_gives_cqlsh_fixed_options_the_statement_on_stdin_and_the_password_in_a_private_file`, `a_failed_statement_keeps_the_code_and_the_version_warning_is_dropped`; `random_cassandra`: `random_calls_answer_as_node`, `cqlsh_is_given_what_node_gives_it` |
| open and doctor: the help, scylla-cqlsh, the password the file cannot hold | `calls_cassandra`: `open_finds_the_program_and_runs_its_help_in_a_private_home`, `scylla_cqlsh_and_a_program_that_cannot_say_its_help_stop_the_target`, `a_password_that_the_credentials_file_cannot_hold_stops_the_target`, `the_doctor_check_asks_the_version_of_the_server` |
| decide: read-only words, commands of cqlsh, first word, reader and block first | `calls_cassandra`: `a_read_only_target_passes_only_select_list_describe_and_desc`, `a_command_of_cqlsh_is_refused_on_every_target_and_under_every_rule`, `a_first_word_that_is_not_letters_is_refused`, `the_reader_and_the_block_list_come_first`; `answers_cassandra::the_kind_answers_as_node`; `random_cassandra` |
| rule warnings, hidden forms, the sample | `calls_cassandra`: `the_warnings_of_the_rules`, `the_password_as_cqlsh_prints_it_is_hidden`, `the_sample_of_init_is_a_valid_entry` |
| TLS through the relay, wrong CA or name, plain without tls | `calls_cassandra`: `with_tls_cqlsh_talks_plain_to_a_loopback_port_of_the_call`, `a_certificate_of_the_wrong_ca_or_name_stops_the_target`, `without_tls_cqlsh_talks_to_the_server_itself` |

## Lines without a test

34 of 4115 lines (the commands of INTERFACES.md):

- `engines/sql/reader.rs`: the number that does not start at a digit (the callers call it only at one), and the refusal that already has its place (none of the reader has one there).
- `engines/sql/words.rs`: the other arm of a window of two words.
- `engines/sql_connection.rs`: a user of a string whose printed forms differ from it: `check_db_name` takes no such character.
- `engines/sql_service/decide.rs`: `allow: "any"`, which the line above has refused.
- `engines/sql_service/kind.rs`, `sqlite.rs`: the closing braces after a refusal of the reader, which is always a refusal.
- `mysql.rs`, `postgres.rs`: the other arm of a sample that is written as an object.
- `sqlite.rs`: the guard when the folders of ksproxy cannot be worked out: it needs a user without a home folder.

## test/rules-at-kinds.test.js (sql)

| Case | Covered by |
| --- | --- |
| the readers of kafka, mongodb, redis, kubernetes, http and the services on http: reader (its postgres line: allow[0]) | `rules_at::a_statement_that_a_rule_names_has_the_place_of_the_rule` |
