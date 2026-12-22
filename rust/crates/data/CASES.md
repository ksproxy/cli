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
| tunnelTo gives the target's own host and port, an IPv6 host in brackets; tls with a certificate check is the only checked case | replay; redis_answers (tunnelTo, tunnelChecksCertificate), redis_cases::the_kind_keeps_the_contract |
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
| the short check: the user of a string (default) gives no warning, a short password does; the user stays hidden | replay |
| open: a refused string fails before anything; a good one opens with its notes; nothing is sent | replay |
| perform and doctor: AUTH with the user and password of the string, SELECT of its db; perform throws a fixed error | replay |
| doctor hides every hidden part of the string in its detail: the password plain, encoded and escaped, and the user | redis_cases::perform_and_doctor_take_the_connection_from_the_string |
| rediss through a tunnel: the tunnel goes to the host and port of the string, and the certificate is checked against that host | replay |
| start: the string from a variable and from a command reaches the server; no part of it in a record, the password in no output | replay |
| start: each refused string skips its target with its text, and no piece of it is in any text | replay |
| start: a reconnect reads the string again, and the new server is used from then on | replay |
| start: "tls": false with rediss:// uses the plain socket and names rediss as not used; the user default gives no short warning | replay |
| ksproxy doctor: a target with a string passes, and nothing of the string is on the screen | replay |
| start: a redis target with a string behind a tunnel: the tunnel goes to the host and port of the string | replay |

## command

`replay` is `tests/command_replay.rs`, on Linux: every call that the JavaScript tests make to the command kind, in the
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
| plain env: a plain value that looks like a secret is refused, a weak one warns, refused names in fromEnv warn | replay |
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
