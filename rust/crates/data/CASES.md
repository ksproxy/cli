# The cases of the JavaScript tests of this part

## redis

The other test files that reach the redis kind (`connection-string`, `doctor-hooks-services`, `extra-ca`,
`portforward-inventory` and the like) are those of other parts; their calls to the kind are in `replay` too.

`replay` is `tests/redis_replay.rs`: every call that the JavaScript tests make to the redis kind, against what Node
answered (`tests/cases/record.sh redis` records them). What such a test asserts beyond the kind (the text of a tool
answer, the log, a start, the screen) is covered by the part that does it. `redis_answers`, `redis_kind` compare the
recorded answers of `rust/answers/`, `redis_words_random` and `redis_random` random calls with Node, the latter with
targets of broken and wrong types. The texts of the kind object are those of Node: `redis_cases`.

### test/redis-kind.test.js

| Case | Covered by |
| --- | --- |
| redis is a brokered kind at the end of the list and meets the contract | redis_cases::the_kind_keeps_the_contract; the list of kinds is the program crate's |
| a redis entry is validated into a target, and every mistake is an inventory error that names the field | replay |
| the words of a command: plain words split on spaces and tabs, each refusal with its short text | redis_answers (readCommand, wordsRefusal), redis_words_random |
| the command name, and the subcommand of a command that has them, are compared without regard to letter case | redis_answers (normalizeWords, matchCommandNamed), redis_words_random |
| every fixed refusal, in upper, lower and mixed case, is refused before any rule and never reviewed | replay |
| decide: the rules of every form, the words given to the reviewer, and the strict reader first | replay |
| the opening line, the secrets, the session record and the notes | replay |
| perform reads the command again, refuses a fixed refusal on any path, and leaves the hiding to the core | replay |
| ksproxy check redis judges the words as the tool would | replay |
| tools/list, AGENT.md and the usage name the redis kind | replay |
| a session with redis targets: rules on the wire, refusals before the server, every audit once, no password anywhere | replay |
| an unlisted command goes to the reviewer and runs when approved; a fixed refusal never reaches the reviewer | replay |

### test/redis-block.test.js

| Case | Covered by |
| --- | --- |
| block is a key of the kind: a missing list and [] give [], a list is copied, anything else is an error | replay |
| block wins over a matching rule, a rule that names a closed command, "any" and review: blocked, with no unmatched | replay |
| block is tried after the reader and before the characters, the fixed refusals and the allow rules | replay |
| a block rule written in small letters blocks as an allow rule written in small letters allows | replay |
| a regex block rule sees the command in capitals: small letters in its plain start never match and get a warning | replay |
| a slow regex block rule counts as matching, with the text that says why; a command over 1000 characters too | replay |
| only narrower (a): no block, a missing block and [] decide the same, and every decision of the table is as without the field | replay |
| only narrower (b): with block, a command is refused with the block text, or decided exactly as without the field | replay |
| block opens nothing: a command that no rule allows is not allowed by a block rule, and the first matching rule is named | replay |
| a regex block rule sees the words joined by single spaces, and a dot also takes a line break | replay |
| perform checks the block list again with the words it reads, so a stale approval or a reviewer cannot run a blocked command | replay |
| forms a block rule does not see: a command inside a script or MULTI, a key written another way, other commands that reach it | replay |
| the warnings: a slow block rule, a small-letter pattern, then an allow rule that a block rule makes dead, each in order | replay |
| the agent notes: one line after the allowed line for a target with a block list, none without | replay |
| the record carries block only when it is not empty, so a session and list_targets of a target without it are unchanged | replay |
| a block word rule with a star inside a longer word is warned about; an allow rule gets no such warning | replay |
| the examples of the page decide as they say | replay |
| a command of 1000 characters is not refused by a regex rule, one of 1002 is: a character outside the basic set counts as two | replay |
| a rule that names a script command opens it, and block still wins: every script command of the kind | replay |
| forms a block rule does not see: the option words, and the case of a key against a pattern, both ways | replay |
| the star warning quotes the word as it is matched: the command name and the subcommand in capitals | replay |

### test/redis-named.test.js

| Case | Covered by |
| --- | --- |
| never wider: every fixed refusal under a rule that names none of its words is the refusal of today, never reviewed | replay |
| never wider: a word that a wildcard matched is not named, even where the same word is written elsewhere in the rule | replay |
| never wider: a word written in one alternative of a regex but matched by another is not named | replay |
| the words that one check tests together must be written by one way of the pattern | replay |
| a regex rule names a word that it writes standing alone, also in an optional group that the match used; never a word that touches an open part | replay |
| the re-check at the call tells a reviewer's approval and "any" from a rule by the decision, never by the text of a rule | replay; redis_cases::a_rule_named_review_or_any_is_checked_as_a_rule |
| only the ASCII letters a to z are put in capitals: a letter that another case maps to ASCII names no command word | replay |
| a word rule is cut on every space character, so it can never name a word that holds one; a regex rule can | replay |
| no silent dead rule: a word rule that names a command of the transport list gets a warning, a rule that works none | replay |
| no silent dead rule: a regex rule that starts with a command of the transport list written out gets the warning; no warning when unsure | replay |
| the page and the code say what a rule takes on: requirepass, scripts, CONFIG SET pairs, and PSYNC with SYNC | no code: it reads docs/ and the JavaScript source, which this part does not change |
| a rule that names the word opens it: the command name, the subcommand, the CONFIG GET argument, BLOCK and other characters | replay |
| whatever the rules say: the commands after which a call cannot read one reply | replay |
| the match tells which words a rule names, in capitals for the command name and the subcommand | redis_answers (matchCommandNamed), redis_words_random |
| perform reaches the decision of decide with the rule that allowed the command, and names nothing for a reviewer or "any" | replay; redis_cases::perform_checks_the_command_again_and_sends_nothing_refused |
| the time limit ends a blocking command that a rule names, and closes its connection | redis_cases::the_time_limit_and_the_stop_end_the_call |
| the warnings come in the order of the rules, also past allow[9] | replay |
| a space that may be missing after a word names nothing: the rule matches, and the closed word stays refused | replay |

### test/redis-tunnel.test.js

| Case | Covered by |
| --- | --- |
| tunnelTo gives the target's own host and port, an IPv6 host in brackets; tls with a certificate check is the only checked case | replay; redis_answers (tunnelTo), redis_cases::the_kind_keeps_the_contract |
| a call through a tunnel sends what a direct call sends: AUTH, SELECT, the command; the stream is the socket | redis_cases::a_call_through_a_tunnel_sends_what_a_direct_call_sends |
| the doctor works on the entry of the trial, only { kind, target } and the tunnel, and on one without a tunnel | redis_cases::the_doctor_pings_with_or_without_a_tunnel |
| TLS runs over the stream and the certificate is checked against the real host: the right name passes, another is refused | not testable yet: ksp-base makes no TLS connection (INTERFACES.md, the engines) |
| connect() that throws, and a tls.connect that throws, are clean failures; the stream of the second is destroyed | redis_cases::a_failed_stream_is_a_clean_failure; the streams are those of ksp-base |
| a stream that ends early or fails ends the call at once with the fixed text, plain and with TLS, and no child is left | redis_cases::a_failed_stream_is_a_clean_failure; the reading of a stream is ksp-base resp, the child is the tunnel's |
| the time limit and the stop signal destroy the stream and leave no child, plain and with TLS | redis_cases::the_time_limit_and_the_stop_end_the_call; the child is the tunnel's |
| the read limit ends the call as for a socket, destroys the stream and leaves no child | redis_cases::the_read_limit_ends_the_call; the child is the tunnel's |
| a real start of a tunnelled redis target: the trial, then calls; nothing of the route in a file, a list or an answer | replay |
| ksproxy doctor on a tunnelled redis target passes, and fails with the layer when the route fails | redis_cases::the_doctor_pings_with_or_without_a_tunnel, a_failed_stream_is_a_clean_failure; the layers of the route are the doctor command's |

### test/redis-uri-env.test.js

| Case | Covered by |
| --- | --- |
| validate: uriEnv in place of host and port; db may be left out; tls is remembered as named or not | replay |
| an entry of today is unchanged, byte for byte: target, record, texts, secrets and the commands it sends | replay |
| the kind meets the contract with a uriEnv entry; secrets names uriEnv first, without nulls; texts name the variable | replay |
| redisConnection: host, port, user, password and db from the string; the target itself is not changed | replay |
| redisConnection: db from the path is 1 to 5 digits within the range; the entry's db wins, and the path is checked all the same | replay; redis_cases::the_db_of_the_path_is_one_to_five_digits_within_the_range |
| redisConnection: each missing part, and the parts of the entry that win | redis_cases::each_missing_part_of_a_string_and_the_parts_of_the_entry_that_win |
| redisConnection: each refused string gives its text, which holds no piece of the string; tunnelTo gives the same | replay |
| TLS: rediss:// or an asking option needs "tls": true; an entry that names tls wins, and the options are then not used | redis_cases::each_missing_part_of_a_string_and_the_parts_of_the_entry_that_win; redis_random (valueProblem) |
| redisConnection: options that are not used give a note that names the known ones and counts the rest | redis_cases::options_that_are_not_used_give_a_note |
| hiddenForms: the password of the string as written, decoded and escaped, the user, the whole string; never throws | replay |
| the user of a string and a short password stay hidden, with no warning | replay |
| open: a refused string fails before anything; a good one opens with its notes; nothing is sent | replay |
| perform and doctor: AUTH with the user and password of the string, SELECT of its db; perform throws a fixed error | replay |
| doctor hides every hidden part of the string in its detail: the password plain, encoded and escaped, and the user | redis_cases::perform_and_doctor_take_the_connection_from_the_string |
| rediss through a tunnel: the tunnel goes to the host and port of the string, and the certificate is checked against that host | replay |
| start: the string from a variable and from a command reaches the server; no part of it in a record, the password in no output | replay |
| start: each refused string skips its target with its text, and no piece of it is in any text | replay |
| start: a reconnect reads the string again, and the new server is used from then on | replay |
| start: "tls": false with rediss:// uses the plain socket and names rediss as not used | replay |
| ksproxy doctor: a target with a string passes, and nothing of the string is on the screen | replay |
| start: a redis target with a string behind a tunnel: the tunnel goes to the host and port of the string | replay |

## command

`replay` is `tests/command_replay.rs`: every call that the JavaScript tests make to the command kind, in the
folders it was made in (`tests/cases/record.sh command "<test files>"`). `command_kind` compares the recorded answers,
`command_random` random calls with targets of broken and wrong types and words that name files in and around the
state folder. What a test asserts beyond the kind (a session, the log, a tool answer) is covered by the part that
does it.

Lines without a test (`src/command.rs`): the empty list for an `allow` that is `any`, which was refused a line before.

The calls of `command-engine` (the runner is `ksp-base`), `allowlist-named`, `kafka-command-named` and
`doctor-hooks-core` to this kind are in `replay` too.

### test/command-kind.test.js

| Case | Covered by |
| --- | --- |
| command is a brokered kind appended to the list and meets the contract | replay |
| a command entry is validated into a target | replay |
| every mistake in a command entry is an inventory error that names the field | replay |
| a regex rule with a lookaround is an inventory error on a command target | replay |
| resolveProgram: an absolute path, a name on the PATH of start, and every reason a program is refused | command_cases::a_program_is_found_on_the_path_and_never_inside_ksproxys_own_folders; command_kind (resolveProgram); ksp-base `command` |
| resolveProgram of project shop refuses a program anywhere in the root state folder, every project included | command_cases::a_program_is_found_on_the_path_and_never_inside_ksproxys_own_folders; ksp-base `command` |
| decide: plain words only, flags only where a rule writes them, the fixed options never repeated | replay |
| a regex rule allows a word that starts with "-" only when the pattern writes it as a whole word | replay |
| a flag in a group that allows zero times is named only when the group was used | replay |
| the opening line, the secrets, open, the record, the notes and the clean-up | replay |
| perform runs the recorded program with the fixed arguments, the words and the secret under the child name | command_cases::perform_runs_the_program_with_the_fixed_arguments_the_words_and_the_secret |
| the tool is listed when the inventory holds a command target, and AGENT.md lists it for a session that has one | replay |
| ksproxy check command takes the words of a call, and refuses a program that cannot be found | replay |
| a session with a command target: the exact call, refusals before any run, the folder removed, every audit once, no secret anywhere | replay |
| a stop of the session during a call kills the child and removes its folder; an unlisted command goes to the reviewer | replay |
| a working folder left by a killed run is removed when the next session starts | replay |
| plain env: a text value beside the secrets, in plainEnv, with the names of the mcp pattern | replay |
| plain env: every refused name, in three letter cases, and the PAGER exception | replay |
| plain env: a plain value that looks like a secret is refused, a weak one and refused names in fromEnv load with no warning | replay |
| plain env: the record holds names only, the child gets the values from the opened target | replay |
| plain env: a session keeps the marker secret of fromEnv out of every place, and the plain names only in the record | replay |

### test/command-block.test.js

| Case | Covered by |
| --- | --- |
| block is a key of the kind: a missing list and [] give [], a list is copied, anything else is an error | replay |
| block wins over a matching rule, a regex rule, a rule that names a word and a wide rule | replay |
| a blocked command is never sent to a reviewer: no unmatched mark, and reviewRoute gives null | replay |
| the block list comes after the shape checks of the words and before every other check | replay |
| a block rule sees the words that follow the program and its fixed arguments, and nothing else | replay |
| a slow regex block rule counts as matching, with the text that says why; a command over 1000 characters too | replay |
| only narrower (a): no block, a missing block and [] decide as the head did, every field the same | replay |
| only narrower (b): with block a command is refused with the block text, or decided exactly as without the field | replay |
| block opens nothing: a command that no rule allows is not allowed by a block rule, and the first matching rule is named | replay |
| forms a block rule does not see: --x=v, the order of flags, a short form, one dash, letter case, a file, another command | replay |
| the same words: an empty word is never there, and one word never holds a space | replay |
| the warning of a regex block rule that surely never matches: a space at the start or end, two spaces, a tab, a line break | replay |
| every "never matches" text is true: a command whose words joined are over 1000 characters is blocked by the warned rule | replay |
| no warned pattern matches any command of a table, and the silent patterns that can match do | replay |
| the warning of a block rule that starts with the program name, which the words do not hold | replay |
| the warning of a block rule with a control character in a word: it never matches | replay |
| the warnings: a slow or never matching block rule first, then the old warnings, then an allow rule that a block rule makes dead | replay |
| the warnings of the block list come in the order of the rules: slow, never matching and first word together | replay |
| the warnings of allow stay as before for a target without block | replay |
| the agent notes: one line after the allowed line for a target with a block list, none without | replay |
| the record carries block only when it is not empty, and the session target decides with it | replay |
| command_exec: a blocked call is refused and no program runs, also with review; other calls run as before | replay |
| the example of the page loads without a warning, and does what the page says | replay |
| the sentences of the page about the words and about rules that stop nothing you meant are true | replay |

### test/command-ping.test.js

| Case | Covered by |
| --- | --- |
| ping and pingEvery are validated; without ping the target has neither | command_ping::ping_and_ping_every_are_validated |
| the web page shows ping and pingEvery beside the other fields; the default 30 is left out | the part web |
| open runs the ping once with the fixed arguments, the secrets and plain values, in a private folder; no call is audited | command_ping::open_runs_the_ping_once_…; the UP line and the log: the part start |
| a ping that fails skips the target with the first line of standard error, else of standard output, secrets hidden | command_ping::a_failed_ping_gives_its_first_line_with_secrets_hidden; the SKIPPED line: the part start |
| open gives the line of a failed ping cut at 300, as the doctor text of this kind is | command_ping::the_line_is_cut_at_300 |
| a ping whose program cannot start skips the target | command_ping::a_program_that_cannot_start_skips_the_target |
| a ping on the timer logs DOWN once, then UP once, with the secret hidden | command_ping::the_health_check_gets_the_line_and_the_texts_of_down_and_up; the timer and the log: the part start |
| a ping that prints "up" and fails is still DOWN | command_ping::the_health_check_gets_the_line_and_the_texts_of_down_and_up |
| one ping of a target runs at a time, and a stop ends the ping that runs | command_ping::two_pings_of_one_target_never_run_side_by_side, a_stop_ends_the_ping_of_the_health_check |
| reconnect runs the ping again, and the timer goes on for the new entry | the part start |
| doctor runs the ping once: OK, or FAIL with the line | command_ping::without_a_ping_nothing_runs_and_doctor_leaves_open_its_ping; the row of the command: the part commands |
| the ping has a time limit, stops with the signal, and keeps to the output limit | command_ping::the_ping_has_a_time_limit_and_keeps_to_the_output_limit, a_stop_ends_the_ping_of_open |
| a target without ping runs nothing at open, at doctor or on the timer | command_ping::without_a_ping_nothing_runs_and_doctor_leaves_open_its_ping |
| two pings of one target never run side by side | command_ping::two_pings_of_one_target_never_run_side_by_side |
| the ping of a target is asked at pingEvery, not at the health round | command_ping (probe_every); the timer: the part start |
| a stop while the ping of open runs ends it, with no SKIPPED line | command_ping::a_stop_ends_the_ping_of_open (`late`); no SKIPPED line: the part start (`start/tests/open.rs`) |
| a ping that did not end on its own never shows an unfinished last line, which may hold a part of a secret | command_ping::an_unfinished_last_line_of_a_cut_off_ping_is_not_shown |
| a ping that a signal ends says so | command_ping::a_failed_ping_gives_its_first_line_with_secrets_hidden |
| a ping that printed more than the output limit fails, also when the program ended with 0 | command_ping::the_ping_has_a_time_limit_and_keeps_to_the_output_limit |
| a reconnect ends the ping of the old entry that still runs, so it is quick | the part start |
| a stop soon after a reconnect with a hung ping is quick | the part start |
| after three reconnects one timer pings the target | the part start |
| doctor itself shows the line of a ping that hangs, before its own time limit | command_ping::the_ping_has_a_time_limit_and_keeps_to_the_output_limit (the limit of the ping); the command: the part commands |
| a ping that cannot run at all skips the target at open, and logs DOWN on the timer | command_ping::a_ping_that_cannot_run_at_all_says_so; the DOWN line: the part start |
| the UP line after a failed ping says that the ping passed | command_ping::the_health_check_gets_the_line_and_the_texts_of_down_and_up; the line: the part start |
| the line: colour codes taken out whole, the next line when the first is empty, secrets hidden once more | command_ping::colour_codes_are_taken_out_and_secrets_hidden_once_more |
| the ping example of the page of the kind loads, and its ping passes and fails as the page says | command_ping::the_ping_example_of_the_page_of_the_kind_passes_and_fails_as_it_says |

## kafka

`replay` is `tests/kafka_replay.rs`: every call that the JavaScript tests make to the kafka kind, in the
folders it was made in, with what a client file holds (`tests/cases/record.sh kafka "<test files>"`). `kafka_kind`
compares the recorded answers, `kafka_random` random calls with targets of broken and wrong types and client files.
The cases of `kafka-command-named` for the command kind are replayed by `command_replay` ("command replay"). The open
of a client file from a source is not replayed: the private file is that of the part secrets (`kafka_cases` has a
stand-in).

Lines without a test (`src/kafka/index.rs`): the empty list for an `allow` that is `any`, which was refused a line
before.
Nor the end of the branch that drops the kept clients at `open`: it is passed only when the lock was poisoned.

### test/kafka-kind.test.js

| Case | Covered by |
| --- | --- |
| kafka is a brokered kind appended to the list and meets the contract | replay |
| a kafka entry is validated into a target | replay |
| every mistake in a kafka entry is an inventory error that names the field | replay |
| the sample is the entry of the documentation and validates | kafka_cases::the_kind_keeps_the_contract, the_texts_of_the_kind_are_those_of_node |
| the first word picks the client from the fixed table and any other first word is refused | replay |
| plain words only: the tokenizer refuses shell syntax, an empty call and a call that is not text | replay |
| the rules use the shared matcher on all the words; a wildcard never takes a flag; a regex rule must write a flag whole | replay |
| fixed refusals: an option that changes the server or the client configuration or names a file, on every path | replay |
| fixed refusals: write flags need writes on and a rule, and a reviewer cannot approve them | replay |
| an abbreviation of a write flag, two characters or more after the dashes, counts as that write flag | replay |
| fixed refusals: a word that points at a file on this machine, except where a name follows --topic, --group, --entity-name or --principal | replay |
| an argument file is refused whatever the rules say | replay |
| a call for a client that was not found is refused with a clear text | replay |
| resolving the clients: the bare name, then name.sh, on PATH or in binDir, and the cases that find none | replay |
| the opening line, the record, the messages and the secret file | replay |
| perform runs the resolved client with the server, the client configuration and the words after the first | kafka_cases::perform_runs_the_client_with_the_server_the_client_configuration_and_the_words |
| the notes for the agent: the table, what is fixed, what is refused, writes and review | replay |
| the tool is listed when the inventory holds a kafka target, and AGENT.md lists it for a session that has one | replay |
| ksproxy check kafka: the words of a call, a client that is missing, and a bad client configuration | replay |
| the client configuration is a secret file: local targets cannot reach it | replay |
| a session with kafka targets: the exact call, every fixed refusal before any run, limits, review, every audit once, no secret anywhere | replay |
| a stop of the session during a call kills the client and removes its folder | replay |

### test/kafka-block.test.js

| Case | Covered by |
| --- | --- |
| block is a key of the kind: a missing list and [] give [], a list is copied, anything else is an error | replay |
| block wins over a matching rule, a regex rule, a rule that names a word and a wide rule | replay |
| a blocked command is never sent to a reviewer: no unmatched mark, and reviewRoute gives null | replay |
| the block list comes after the shape checks of the words and before every other check | replay |
| a block rule sees the words as an allow rule does: the client name is the first word, ksproxy options are not there | replay |
| a slow regex block rule counts as matching, with the text that says why; a command over 1000 characters too | replay |
| only narrower (a): no block, a missing block and [] decide as the head did, every field the same | replay |
| only narrower (b): with block a command is refused with the block text, or decided exactly as without the field | replay |
| block opens nothing: a command that no rule allows is not allowed by a block rule, and the first matching rule is named | replay |
| forms a block rule does not see: --x=v, the order of flags, a short form, one dash, letter case, a file, another client | replay |
| the same words: an empty word is never there, and one word never holds a space | replay |
| the warning of a regex block rule that surely never matches: a space at the start or end, two spaces, a tab, a line break | replay |
| every "never matches" text is true: a command whose words joined are over 1000 characters is blocked by the warned rule | replay |
| no warned pattern matches any command of a table, and the silent patterns that can match do | replay |
| the warning of a block rule whose first word no command can have: a program name with .sh, a capital, a dash, a character that is not plain | replay |
| the first-word warnings are true: no command that starts with the word runs, with any allow list | replay |
| the warning of a block rule with a control character in a word: it never matches | replay |
| the warnings: a slow or never matching block rule first, then the old warnings, then an allow rule that a block rule makes dead | replay |
| the warnings of the block list come in the order of the rules: slow, never matching and first word together | replay |
| the warnings of allow stay as before for a target without block | replay |
| the agent notes: one line after the allowed line for a target with a block list, none without | replay |
| the record carries block only when it is not empty, and the session target decides with it | replay |
| kafka_exec: a blocked call is refused and no client runs, also with review; other calls run as before | replay |
| the example of the page loads without a warning, and does what the page says | replay |
| the sentences of the page about rules that stop nothing you meant are true | replay |
| the page says that doctor runs its own fixed check, and the code does | kafka_cases::the_doctor_lists_the_topics_and_hides_what_the_client_file_holds; the page is not of this part |

### test/kafka-command-named.test.js

| Case | Covered by |
| --- | --- |
| command: a first word with "-" is allowed by a rule that writes it, and refused by every wildcard | command replay |
| command: a word that repeats a fixed option is allowed by a rule that writes it, and refused by every wildcard | command replay |
| command: a written word may hold any character but a control character; no shell sees it | command replay |
| command, never wider: every built-in refusal stays under every wildcard and every unwritten part of a regex | command replay |
| matchNamedFlags: what one rule names, or null; a word with "-" must be named | command_kind (matchNamedFlags), command_random |
| kafka: an option of the fixed list is allowed by a rule that writes it and its value, and refused by a wildcard | replay |
| kafka: a path word and a word with "@" are allowed when a rule writes them | replay |
| kafka: a write flag needs writes on and a rule that names it; a word rule stopped by writes gets a warning | replay |
| kafka: a write flag that a regex rule writes in another alternative is not named | replay |
| kafka: a first word outside the table runs kafka-WORD when a word rule names it, looked for at the open | replay |
| kafka: a first word that only a regex rule names is looked for at its first call | replay |
| kafka: a word rule may start with *, ... or a client word; a regex rule loads whatever its first word | replay |
| kafka, never wider: every built-in refusal stays under every wildcard and every unwritten part of a regex | replay |
| kafka: the notes for the agent say what a rule can open | replay |
| kafka: the write flags are for the six clients; every client outside the table needs writes, a consumer too | replay |
| kafka: a named client outside the table needs writes, and its word rule gets the warning without them | replay |
| kafka: --bootstrap-server and --command-config are set by ksproxy, in every form, whatever the rules name | replay |
| kafka: a word rule whose first word cannot be a client loads, and gets a warning | replay |
| kafka: perform takes the client of the first word only from the target or a new look-up, never from the prototype | replay |
| kafka: the notes for the agent say what ksproxy sets, which clients need writes, and that a named client may consume | kafka_kind (agentSection) |
| matchNamedFlags takes a way: the ways of matchNamed that name every flag, counted from 0 | command_kind (matchNamedFlags), command_random |
| two alternatives that each write one of two flags pass the flag test of main; a fixed option needs a way that names it | replay; command replay |
| a flag in a group that the match may skip is named when the group was used | replay; command replay |
| kafka: a closed option is the reason, before the first word, whatever the rules name | replay |
| kafka: "--" and "-" are not options that ksproxy sets | replay |
| never narrower than main: a flag that the pattern writes whole passes, whichever way matched it | replay; command replay |
| the file decides: a flag in a group that may be skipped is allowed when the group was used | command replay |
| a check that main refused whatever the rules opens only for a word that the way names, never by the text test alone | replay; command replay |
| matchNamedFlags goes past way 0 of matchNamed: a flag in a skippable group that only a later way names | command replay; command_kind (matchNamedFlags), command_random |
| the pair rule: two alternatives that each name one of two words do not open a check that tests every word | replay; command replay |
| kafka: with writes on, a write flag passes only when the way that allows the command names it where it stands | replay |
| kafka: a word that touches an open part of the pattern is not named, so it is decided as on main | replay |
| command: a word that touches an open part of the pattern is not named, so it is decided as on main | command replay |
| a word in a group, or before one, still stands alone and is named | replay; command replay |
| a rule that the base names nothing for still has the flag test of main | replay; command replay |
| kafka: an option of the fixed list that a rule names opens only when the same way names its value | replay |
| kafka: the forms that write the value are allowed, two words or glued, and the option as the last word | replay |
| kafka: a way that names the option and another way that names its value do not add up; the refusal is fixed | replay |
| kafka: an abbreviation of an option of the fixed list is that option: it opens only with its value | replay |
| kafka: a whole option of the six clients that is a start of a fixed name keeps its answer | replay |
| a flag before a space that may be missing is written whole, as on main, but not named | replay; command replay |
| kafka: for a client outside the table every start of a fixed name is that option: it opens only with its value | replay |
| kafka: a start of a name whose value is a file, a configuration or a property is that option | replay |
| kafka: the everyday options keep an open value for every client, also outside the table | replay |
| kafka: a start of one letter counts, with one dash or two | replay |
| kafka: an option that sets properties takes several values, and the rule must write each of them | replay |
| kafka: a rule that names a fixed option but leaves its value open gets the warning, and the refusal carries needs | replay |
| kafka: --broker is a whole option only for kafka-configs; elsewhere it is a start of --broker-list | replay |
| kafka: a value glued to the option with "=" is the value: the word after it is not | replay |
| kafka: an everyday name is not exempt for a client where it is a start of a fixed option | replay |
| kafka: --formatter is an everyday name; --formatter-config and its longer starts stay fixed | replay |
| kafka: for an option that takes several values the need says that every value must be written | replay |
| command and kafka: a flag passes a regex rule when the rule names it or the pattern writes it whole, as RULES.md says | replay; command replay |

## mongodb

`replay` is `tests/mongodb_replay.rs`: every call that the JavaScript tests make to the mongodb kind
(`tests/cases/record.sh mongodb "<test files>"`). `mongodb_kind` compares the recorded answers of document.js and
index.js, `mongodb_random` random documents, targets and connection strings with Node, and what is sent for an
allowed call. The script of mongosh is the same text as in Node.

Lines without a test (`src/mongodb/index.rs`): the end of `and` for a list without a comma, and no list it is given is
such a one. Nor the question of `open` to a string that cannot be rewritten for its tunnel: a string without a scheme
is refused before it.

### test/mongodb-kind.test.js

| Case | Covered by |
| --- | --- |
| mongodb is a brokered kind appended to the list and meets the contract | replay |
| mongoshBin: the test override or mongosh | ksp-base `paths`; mongodb_cases::open_asks_once_whether_a_read_only_server_is_ferretdb |
| a mongodb entry is validated into a target | replay |
| every mistake in a mongodb entry is an inventory error that names the field | replay |
| the reader: one JSON object of at most 64 KiB and 20 levels, string keys without NUL, a command name first | mongodb_kind (readCommand), mongodb_random |
| the words: the command name, then the collection when the first value is a string; explain adds its inner words | mongodb_kind (judgeCommand), mongodb_random |
| a command whose value is an Extended JSON value other than a number is refused for every rule: the words hold a name | mongodb_cases::a_value_in_extended_json_other_than_a_number_is_no_name, replay, mongodb_random |
| rules of every form decide on the words, case-sensitively | replay |
| the fixed refusals hold against a rule of every form | replay |
| the read list, writes and the never-allowed list as built | replay |
| boundCommand: find and aggregate return one bounded batch, and the timed commands get maxTimeMS | mongodb_kind (boundCommand), mongodb_random (what is sent) |
| passwordParts: the password of the connection string and of every option named ...password, as written and decoded | mongodb_kind (passwordParts), mongodb_random (uri) |
| the fixed script: connects, parses, runs, closes an open cursor, prints; an error is one short line and exit 1 | mongodb_cases::the_fixed_script_is_that_of_node: the same text; what it does is tested in Node |
| the fixed script sends a read, and its killCursors, by the read preference of the connection string | mongodb_cases::the_fixed_script_is_that_of_node, perform_gives_the_fixed_arguments_and_the_call_in_the_environment (MGO_READ) |
| the fixed script is short, fixed and holds no way to run other code | mongodb_cases::the_fixed_script_is_that_of_node |
| the session functions: opening line, secrets, open with the checks of the connection string, record, notes | replay |
| the tool: the audit keeps the command name and the collection only; check reads one JSON argument | replay |
| the tool is listed when the inventory holds a mongodb target, and AGENT.md lists it | replay |
| only a read of data goes by the read preference; a write, $out, $merge, a question about one server and every other command go to the primary | replay |
| perform: the argument array is byte-identical for every input, and everything else travels in the environment | replay |
| FerretDB: open asks buildInfo once for a read-only target and warns the owner; a question that fails opens as before | mongodb_cases::open_asks_once_whether_a_read_only_server_is_ferretdb |
| FerretDB: doctor and start show the note as a WARN line of the target, never to the agent, and the target opens | replay |
| ksproxy check mongo takes the document as one JSON argument | replay |
| a session with a mongodb target: bounded calls, fixed refusals before any run, audit without values, no secret anywhere | replay |
| an unlisted read command goes to the reviewer and runs when approved | replay |

### test/mongodb-block.test.js

| Case | Covered by |
| --- | --- |
| block is a key of the kind: a missing list and [] give [], a list is copied, anything else is an error | replay |
| a block rule with an ending +key:NAME is an inventory error, whatever the NAME and the case of the word | replay |
| a regex block rule that looks for +key: is accepted and warned about; a word rule is split on white space like the matcher | replay |
| the plain matcher of a block rule decides as matchNamed of an allow rule on the words of every kind of command | mongodb_random (block and allow rules of the same words) |
| block wins over a matching rule, a rule that names the command, writes, joins and review: blocked, with no unmatched | replay |
| block is tried after the reader and before every field, built-in list and ending | replay |
| a slow regex block rule counts as matching, with the text that says why; a command over 1000 characters too | replay |
| only narrower (a): no block, a missing block and [] decide the same, and every decision of the table is as without the field | replay |
| only narrower (b): with block, a command is refused with the block text, or decided exactly as without the field | replay |
| block opens nothing: a command that no rule allows is not allowed by a block rule, and the first matching rule is named | replay |
| a regex block rule sees the words joined by single spaces; a word never holds a line break, so the dot of the base is not needed | replay |
| forms a block rule does not see: a command inside applyOps or bulkWrite, a stage, a join, a name inside the document | replay |
| forms a block rule does not see: explain, letter case of a command name, the words are not the keys of an ending | replay |
| forms of the notes: no empty word, no word with a space, one dot counts one unit, a star never takes a flag-like word | replay |
| performMongo judges with the very words of decide, also inside explain, for a cursor and for a view | replay |
| the warnings: a slow block rule, then an allow rule that a block rule makes dead, each rule in order | replay |
| the agent notes: one line after the allowed line for a target with a block list, none without | replay |
| the record carries block only when it is not empty, so a session and list_targets of a target without it are unchanged | replay |

### test/mongodb-named.test.js

| Case | Covered by |
| --- | --- |
| a rule may end with +key:NAME endings; a wrong ending is an inventory error that shows the form | replay |
| a command outside the read list needs writes and, unless it changes data, a rule that names its command word | replay |
| without writes only the read list runs, whatever the rules name; a refusal that writes would lift says so | replay |
| never wider: rows recorded from main decide as on main | replay |
| deleteIndexes is a command on no list: it needs writes and a rule that names it | replay |
| viewOn at any depth needs joins only in a command that only a naming rule opens | replay |
| two words a check tests together: the regex names the command word only on its own way | replay |
| ruleWarnings: an ending +key:$out or +key:$merge on a target without writes never opens anything | replay |
| a key or a stage is open only where an ending of the matching rule names it, at any depth | replay |
| the fields stay: a write needs writes, a join or a view needs joins, each refusal says which field | replay |
| ruleWarnings: a word rule that writes stops gets a warning, with the slow regex warnings | replay |
| never wider: a closed thing that no rule names is refused as on the base commit, under every rule form | replay |
| the run judges again with the rule that allowed the command, and bounds a named getMore | replay |
| boundCommand: getMore returns a batch of at most 100; other commands are left as they are | mongodb_kind (boundCommand), mongodb_random (what is sent) |
| the agent notes say what a rule can open, and no longer say never | replay |
| doctor: a ping reply with ok 1 is answered; any other reply is not | mongodb_cases::the_doctor_pings_and_only_ok_1_is_an_answer |

### test/mongodb-tunnel.test.js

| Case | Covered by |
| --- | --- |
| uriPieces: the pieces joined again give the string back, and passwordParts reads the same user information | mongodb_cases::the_pieces_of_a_string_joined_again_give_it_back, mongodb_random (uri) |
| tunnelTo: the one host of the connection string, with port 27017 when it names none | replay |
| tunnelTo: every refusal with its exact text, in any spelling of an option name, and no part of the string in it | replay |
| throughTunnel: the host list replaced as text, directConnection=true once, a / added when there is no path | mongodb_kind (throughTunnel), mongodb_random (uri) |
| throughTunnel: the wait for the server is the driver's own 30 s, unless the string names one | mongodb_kind (throughTunnel), mongodb_random (uri) |
| every hidden part of the string is still in the rewritten string as written, and so hidden by the core where mongosh prints it | replay |
| perform: the exact arguments and string with and without a tunnel; with one, the string and the loopback address are hidden | replay |
| doctor works on the entry of the trial, without the extras of open, through the tunnel | mongodb_cases::the_doctor_pings_and_only_ok_1_is_an_answer |
| a real start: the trial and the open through the tunnel, calls with the rewritten string, refusals SKIPPED, nothing of the route or the port for the agent | replay |
| ksproxy doctor passes on a tunnelled mongodb target, the trial and the check each with the rewritten string | mongodb_cases::the_doctor_pings_and_only_ok_1_is_an_answer; the trial is the doctor command's |

## test/hidden-forms.test.js (redis, mongodb)

| Case | Covered by |
| --- | --- |
| redis: a reply over the read limit gives the same answer whatever the length of the password | `brokered::a_reply_over_the_read_limit_gives_the_same_answer_whatever_the_length_of_the_password` |
| redis: the escaped password past the read limit or across the visible limit is never shown in part | `brokered::the_escaped_password_past_a_limit_is_never_shown_in_part` |
| mongodb: the decoded password past the read limit or across the visible limit is never shown in part | `brokered::the_decoded_mongodb_password_past_a_limit_is_never_shown_in_part` |

## test/secret-wiring.test.js (command)

| Case | Covered by |
| --- | --- |
| command: the hidden forms of a secret, and no warning for an argument that looks like a secret | `command_kind` (recorded calls of hiddenForms and ruleWarnings) |

## test/rules-at-kinds.test.js (kafka, mongodb, redis)

| Case | Covered by |
| --- | --- |
| the readers of kafka, mongodb, redis, kubernetes, http and the services on http: reader | `rules_at::the_readers_of_kafka_mongodb_and_redis_and_the_check_of_a_redis_rule` |
