# The cases of the JavaScript tests of the kind local

`replay` is `tests/replay.rs`: every call that the JavaScript test makes to the kind, in the folder it made it in, against what Node answered (`tests/cases/record.sh` records them). It and `tests/random.rs` run on Linux only, where they were recorded. The number is how many different calls. What such a test asserts beyond the kind (the program that then runs, the text of a tool answer, the log, the screen) is covered by the part that does it.

Left out of `replay`: 15 calls of `decide` for another system (the kind decides for the system it runs on; `ksp-base` covers the platform argument), and, as root only, 1 call on a folder that only another user cannot read.

The calls of `src/kinds/local/` by modules of `src/` are also in the recorded answers (`tests/answers.rs`), and random ones in `tests/random.rs`.

Lines without a test (`src/kind.rs`): the refusal when `local_scope` fails. It fails only where ksproxy finds no home folder, and then the folder check before it has refused.

## test/local-decide.test.js

| Case | Covered by |
| --- | --- |
| table: cat a.txt is allowed and the argv is the token array | `replay`, 1 |
| table: cat sub/b.txt, cat ./a.txt, cat new.txt and cat . are allowed | `replay`, 4 |
| table: ls, ls -l sub and a git log with flags and a range are allowed only by rules that write the flags | `replay`, 3 |
| table: ls ... allows ls sub, and ls -l ... allows ls -l sub | `replay`, 3 |
| table: a wildcard never matches a flag, whether it is short, long or long with a value | `replay`, 10 |
| table: cat /etc/hosts is refused as not a plain argument | `replay`, 1 |
| table: a trailing slash is removed before the path is resolved | `replay`, 8 |
| table: a folder that contains a kubeconfig of the inventory is refused | `replay`, 2 |
| table: ".." in any position is refused as contains ".." | `replay`, 3 |
| table: links that lead out are refused as outside the folder | `replay`, 4 |
| table: a dangling link is refused as unresolvable | `replay`, 2 |
| table: a link to the state folder is ksproxy files | `replay`, 2 |
| table: shapes that are not plain are refused as not a plain argument | `replay`, 11 |
| table: a literal token of the rule is exempt, so curl -d@payload.json example.org is allowed | `replay`, 3 |
| table: venv/bin/run, a link to a program outside the folder, is allowed because the program token is exempt | `replay`, 2 |
| table: a hard link to an outside file is allowed: it cannot be told apart by path (documented limit) | `replay`, 1 |
| table: absolute paths and flag values outside the folder are never plain | `replay`, 7 |
| a session target that still carries allowOutsidePaths: true is treated like any other: the key is ignored | `replay`, 7 |
| a literal rule names one outside file explicitly and allows exactly that command | `replay`, 4 |
| table: rule order, the first rule that allows wins | `replay`, 2 |
| table: when the first matching rule refuses its wildcard, a later literal rule still allows | `replay`, 3 |
| the first problem seen is the one reported, and a rule that does not match adds none | `replay`, 3 |
| table: ./run.sh is allowed, and the program token is chosen by the rule and exempt from the checks | `replay`, 3 |
| table: cat a.txt; id is refused by the tokenizer | `replay`, 1 |
| table: rm a.txt is refused as not on the allowlist | `replay`, 1 |
| table: -rf x is refused because it starts with a dash | `replay`, 1 |
| tokenizer refusals pass through: empty, too long, quotes, not a string | `replay`, 8 |
| an empty allowlist refuses with its own short reason | `replay`, 1 |
| a rule without a wildcard has nothing to check: only the literal tokens count | `replay`, 3 |
| "..", ".", and names that merely contain dots | `replay`, 7 |
| an absolute path is not plain, also one into the working folder or a sibling that shares its prefix | `replay`, 3 |
| every wildcard-matched argument is checked, not only the first | `replay`, 7 |
| assignment-shaped and glued arguments are not plain | `replay`, 11 |
| the first token is exempt from the folder check, with or without a slash, but the rule must name it | `replay`, 4 |
| a path that does not exist is judged by where it would be | `replay`, 2 |
| a symlink inside the folder that stays inside it is fine | `replay`, 1 |
| a working folder that is reached through a symlink still works, and a missing folder is judged by where it would be | `replay`, 4 |
| the config folder is off limits too, found by its configured path | `replay`, 3 |
| a working folder that is, contains or sits inside ksproxy's own folders is refused as not allowed | `replay`, 5 |
| the agent-facing folder refusal never quotes a path | `replay`, 5 |
| table: any command is refused when cwd is the home directory, the root, or a folder that cannot be resolved | `replay`, 3 |
| table: a tampered session with allow "any", or anything that is not a list, is refused | `replay`, 5 |
| a session written without a protected list still protects the state and config folders | `replay`, 3 |
| the state folder is found by its real path and by the path as configured when it is a symlink | `replay`, 2 |
| a state folder that does not exist is still protected by its configured path | `replay`, 2 |
| the folder check runs before the allowlist | `replay`, 1 |
| the default environment is process.env | `replay`, 2 |
| failures that are not refusals are thrown | `replay`, 1 |
| tampered rules are ignored: a non-string, a leading * and a leading ... never allow anything | `replay`, 7 |
| a local target of project shop refuses another project's state, the root session and every project file | `replay`, 8 |
| when several rules match loosely, the most useful refusal is reported, not "not a plain argument" | `replay`, 4 |

## test/local-inventory.test.js

| Case | Covered by |
| --- | --- |
| the sample local rules are useful under the flag-free wildcard rule | `replay`, 10 |
| the sample inventory carries one local target and it is normalised | `replay`, 1 |
| defaults: allow and description | `replay`, 1 |
| an empty inventory has an empty local list, and the folder is tidied | `replay`, 2 |
| allowOutsidePaths is no longer accepted, with any value: it is an unknown key like a typo | `replay`, 5 |
| cwd is required, absolute or ~/ | `replay`, 4 |
| allow "any" is an inventory error for a local target | `replay`, 1 |
| allow must be an array of valid rules | `replay`, 3 |
| unknown keys and a bad description are errors | `replay`, 2 |
| names follow the same rules, are unique within local and across kinds | `replay`, 1 |
| every local rule must start with the program name: not "*", not "..." | `replay`, 5 |
| the program-name rule is for local targets only | the other kinds: parts ssh and kube |

## test/rules-local.test.js

| Case | Covered by |
| --- | --- |
| validate: a regex rule of a local target must start with the program name | `replay`, 20 |
| decide: a matching regex rule allows plain arguments inside the folder and gives the argv | `replay`, 2 |
| decide: a regex rule on a local target allows only the flags it writes out | `replay`, 3 |
| decide: a regex rule cannot reach outside the folder, protected paths, ksproxy files or secret files | `replay`, 6 |
| decide: a regex rule cannot allow another program than the one it names | `replay`, 2 |
| decide: the shell syntax refusal comes before any regex rule | `replay`, 3 |
| decide: a regex rule without a usable program name, as in an edited session, is never used | `replay`, 2 |
| decide: the first rule that matches wins, of either sort, and a refused match is reported | `replay`, 4 |
| decide: the reviewer still gets unmatched and argv when no rule of either sort matches | `replay`, 1 |

## test/local-named.test.js

| Case | Covered by |
| --- | --- |
| never wider: with no named argument every decision is the one of main, under * ... regex, lists and programs | `replay`, 2000 |
| never wider: "any" is still not a usable allowlist and still an inventory error | `replay`, 5 |
| a regex rule allows the flags it writes out | `replay`, 3 |
| a regex rule allows a secret-looking name it writes out, and \S+ does not | `replay`, 6 |
| a word is written only when it stands alone in the pattern | `replay`, 13 |
| a word that the pattern writes in another alternative is not named | `replay`, 3 |
| a written word of a regex rule still keeps to the folder, protect, ksproxy files and paths | `replay`, 9 |
| a regex rule judges each word that it does not write out as before | `replay`, 6 |
| a word rule allows a word with characters outside the plain set when it writes the word | `replay`, 4 |
| a quote in a word that a wildcard matched is refused as before | `replay`, 12 |
| a word with a bad character is named only at the place that the rule writes it | `replay`, 3 |
| a control character is refused even in a word that a rule writes | `replay`, 2 |
| a bad character that no rule allows is never sent to the reviewer or to the programs list | `replay`, 3 |
| when a rule names the bad word but refuses another word, its own reason is shown | `replay`, 3 |
| the programs list and the review still see plain commands as before | `replay`, 2 |
| a named word reaches the program as it is, with no shell between | `replay`, 2 |
| the agent is told that a word written in a rule may hold other characters, and which options a rule opens | `replay`, 2 |
| a written word of a regex rule is checked whole and by each value it carries | `replay`, 12 |
| with paths, each value of a written word that is a path must lie inside them | `replay`, 5 |
| a written word is cut at every separator, and each part is checked as a path | `replay`, 10 |
| an empty part of a written word is not a path, and "." is the folder | `replay`, 8 |
| two alternatives that each write one of two words do not add up | `replay`, 8 |
| a word that a fixed-width wildcard took is not named | `replay`, 2 |
| a written value glued to a short flag that holds "/" is refused, and the ways out | `replay`, 4 |
| a written word or value that starts with "~" is refused, since a program may read it as the home folder | `replay`, 8 |
| the text after each separator of a written word is checked as a path | `replay`, 3 |
| a written word is cut at each separator on its own, and every part is checked | `replay`, 12 |

## test/local-block.test.js

| Case | Covered by |
| --- | --- |
| block is a key of the kind: a missing list and [] give [], a list is copied, anything else is an error | `replay`, 7 |
| a block rule may start with a wildcard or be a regex that names no program: it opens nothing | `replay`, 6 |
| block wins over a matching rule, a rule that writes the flags out, a regex rule, programs mode and review | `replay`, 14 |
| block is tried after the words are read, and before every other check | `replay`, 15 |
| the plain matcher of a block rule is matchRule on the tokens, a literal \* is a word | `replay`, 7 |
| a slow regex block rule counts as matching, with the text that says why; a command over 1000 characters too | `replay`, 5 |
| only narrower (a): no block, a missing block and [] decide the same, and review and programs change nothing | `replay`, 420 |
| only narrower (b): with block, a command is refused with the block text, or decided exactly as without the field | `replay`, 1800 |
| block opens nothing: a command that no rule allows is not allowed by a block rule, and the first matching rule is named | `replay`, 4 |
| forms a block rule does not see: the same file by another path, a program by its full path, a program that runs another | `replay`, 25 |
| forms of the notes: an empty word cannot happen, a space inside a word cannot happen, letter case, a star never takes a flag | `replay`, 15 |
| what the words do not hold cannot be blocked: the folder, the files and the symlink are never looked at | `replay`, 2 |
| the folder check and a target without a usable allowlist come before the block list | `replay`, 2 |
| the warnings: a slow block rule, then an allow rule that a block rule makes dead, each in order | `replay`, 12 |
| the agent notes: one line after the allowed line for a target with a block list, none without | `replay`, 4 |
| the record and forCheck carry block only when it is not empty, so the session of a target without it is unchanged | `replay`, 10 |
| the first word of a block rule: * blocks one-word commands, * ... a program word without a minus, ... every command | `replay`, 8 |
| a regex block rule refuses a command of over 1000 characters, an emoji counting as two | `replay`, 2 |

## test/local-paths.test.js

| Case | Covered by |
| --- | --- |
| L1 precondition: the padded form really opens the outside file for a program that runs in the folder | a fact about the system, not about ksproxy: nothing to port |
| L1: ./ x 250 before a link to an outside file is refused as outside the folder | `replay`, 1 |
| L1: ./ x 250 before a link to a protected kubeconfig is refused as ksproxy files | `replay`, 1 |
| L1: ./ x 497 is longer than the 512-byte cap, so the padded form is refused before anything is joined | `replay`, 3 |
| L1: self/ x 200 then a link is never allowed | `replay`, 3 |
| L1: x/ x 600 then y is refused as argument too long | `replay`, 1 |
| L1: an argument is capped at 512 bytes before it is joined: 512 passes, 513 is refused | folder.js, part trunk: `ksp-base` CASES-engines.md, `a_padded_argument_is_judged_by_what_it_opens`, `realish_*` |
| L1: the 1000-byte limit on the joined path stays as a backstop, with the same message | folder.js, part trunk: `ksp-base` CASES-engines.md, `a_padded_argument_is_judged_by_what_it_opens`, `realish_*` |
| L1: a folder longer than 400 bytes is refused, one of exactly 400 is not | `replay`, 1 |
| L1: a directory that cannot be searched cannot be examined | `replay`, 1 |
| L1: a name too long for the system cannot be examined, a dangling link and a loop are unresolvable | folder.js, part trunk: `ksp-base` CASES-engines.md, `a_padded_argument_is_judged_by_what_it_opens`, `realish_*` |
| L1: harmless spellings are allowed: ./a.txt, sub//b.txt, ././a.txt, ., ./ | `replay`, 8 |
| L1: simplifying does not hide a link, a missing file or a dotted name | folder.js, part trunk: `ksp-base` CASES-engines.md, `a_padded_argument_is_judged_by_what_it_opens`, `realish_*` |
| L1 through callTool: the padded link is refused and the outside file is never printed | `replay`, 4 |
| realish: an error other than a missing path means null, a missing path or a file in the way climbs | folder.js, part trunk: `ksp-base` CASES-engines.md, `realish_follows_links_and_appends_what_does_not_exist`, `realish_is_none_for_every_error_but_a_missing_path` |
| realish: a path too long for the system is null | folder.js, part trunk: `ksp-base` CASES-engines.md, `realish_follows_links_and_appends_what_does_not_exist`, `realish_is_none_for_every_error_but_a_missing_path` |
| cleanPath: relative and empty entries and entries inside the folder are dropped | folder.js, part trunk: `ksp-base` CASES-engines.md, `clean_path_drops_relative_entries_and_entries_inside_a_folder` |
| cleanPath: safe entries stay as written and in order | folder.js, part trunk: `ksp-base` CASES-engines.md, `clean_path_drops_relative_entries_and_entries_inside_a_folder` |
| cleanPath: nothing left gives the default, also for an empty, missing or odd value | folder.js, part trunk: `ksp-base` CASES-engines.md, `clean_path_drops_relative_entries_and_entries_inside_a_folder` |
| cleanPath: an entry that cannot be resolved is dropped, and so is everything when the folder cannot be resolved | folder.js, part trunk: `ksp-base` CASES-engines.md, `clean_path_drops_relative_entries_and_entries_inside_a_folder` |
| L2 precondition: with a relative PATH entry the program of the same name in the folder is the one that runs | a fact about the system, not about ksproxy: nothing to port |
| L2 through callTool: a program planted in the folder does not run for a PATH that points at the folder | `replay`, 21 |
| L2 through callTool: a session without a path runs with the default one | `replay`, 3 |
| L3: sessionProtected lists the kubeconfigs, then both own folders as configured and real, without duplicates | folder.js, part trunk: `ksp-base` CASES-engines.md, `session_protected_lists_the_files_then_the_own_folders_once` |
| L3: folders recorded by start stay protected when the environment of the reader does not set them | folder.js, part trunk: `ksp-base` CASES-engines.md, `session_protected_lists_the_files_then_the_own_folders_once` |
| L3: a link into the recorded config folder is refused as ksproxy files from another environment too | `replay`, 1 |
| L5: the folder is replaced in other letter cases on a case-insensitive platform only | `replay`, 1 |
| L5: the folder as resolved and as the system spells it are replaced, and a cwd of // is left alone | `replay`, 3 |
| L5 through callTool: a folder whose letter case differs from the configured one is not leaked by pwd | runs only where names ignore case (macOS); the `pwd` it runs is part agent, the check `ksp-base` `is_inside` |
| B1 realish: on darwin only, exactly the leading /System/Volumes/Data component is dropped | folder.js, part trunk: `ksp-base` CASES-engines.md, `the_data_spelling_is_judged_like_the_plain_one_on_darwin` |
| B1 realish: an existing path in the Data spelling has the same real path as the plain one on darwin, and is kept elsewhere | folder.js, part trunk: `ksp-base` CASES-engines.md, `the_data_spelling_is_judged_like_the_plain_one_on_darwin` |
| B1: a folder given in the /System/Volumes/Data spelling is treated exactly like the plain spelling | `replay`, 12 |
| B1: links are judged the same way through the Data spelling | folder.js, part trunk: `ksp-base` CASES-engines.md, `the_data_spelling_is_judged_like_the_plain_one_on_darwin` |
| B1: the home folder and ksproxy folders given in the Data spelling are refused | `replay`, 1 |
| B2: a command with 2,000 arguments and 50 protected entries checks each distinct argument once | `replay`, 2 |
| B2: about 1,300 distinct arguments and 50 protected entries cost the same per argument, not per protected entry | `replay`, 5 |
| B2: rules that all match loosely do not repeat the work for the same argument | `replay`, 4 |
| B3 cleanPath: an entry inside any local target folder is dropped, entries elsewhere stay | folder.js, part trunk: `ksp-base` CASES-engines.md, `clean_path_drops_relative_entries_and_entries_inside_a_folder` |
| B3 through callTool: with targets A and B, a PATH entry inside B is not used when running on A | `replay`, 5 |
| B5 scrubOutput: a path is replaced only where no path character follows it | `replay`, 1 |
| B5 scrubOutput: the longer path wins where both could match, and text already replaced is never rewritten | `replay`, 4 |
| B5 scrubOutput: the plain spelling of a folder given in the Data spelling is hidden on darwin only | `replay`, 1 |

## test/local-programs.test.js

| Case | Covered by |
| --- | --- |
| programs is kept with paths, next to listed rules, and paths are cleaned like protect | `replay`, 4 |
| review may be used with programs, and paths without programs is allowed and kept | `replay`, 3 |
| programs without paths is an inventory error | `replay`, 2 |
| a programs list that is not 1 to 50 bare names without repeats is an inventory error | `replay`, 21 |
| "* ..." and every other rule that starts with * or ... is an inventory error, with or without paths and programs | `replay`, 17 |
| bad paths entries are inventory errors, like bad protect entries, and come before the programs errors | `replay`, 21 |
| paths and programs are for local targets only | the other kinds refuse the keys: their own parts |
| protect keeps its own messages after sharing its entry checks with paths | `replay`, 4 |
| the rules in allow are tried first, then programs | `replay`, 5 |
| a rule whose path is outside paths gives that refusal; programs give the same one for the same path | `replay`, 5 |
| no program is refused for being listed: the owner chose it | `replay`, 3 |
| a program that is not listed, or not written exactly as listed, is not on the allowlist, and the reason names the programs | `replay`, 8 |
| a regex rule that runs out of time keeps its own refusal on a target with programs | `replay`, 1 |
| find with -exec, -execdir, -ok or -okdir is refused | `replay`, 14 |
| tar with a refused short option is refused, in a group of short flags and in its first word without a dash | `replay`, 16 |
| tar with a refused long option is refused, whole or shortened | `replay`, 29 |
| tar options that only share a prefix with a refused option are not refused | `replay`, 9 |
| tar, cpio and pax refuse every argument that holds ":", which they can read as a remote archive | `replay`, 13 |
| zip with -TT or --unzip-command, and unzip with -:, are refused, also in a group or shortened | `replay`, 11 |
| cpio with --insecure or --rsh-command is refused, whole, shortened and with a separate value | `replay`, 12 |
| sort --compress-program, split --filter, install --strip-program and sdiff or diff3 --diff-program are refused, in every form | `replay`, 22 |
| the exact options of sort, split, install, sdiff and diff3 that only share a start with a refused one are not refused | `replay`, 12 |
| REFUSED_OPTIONS lists the programs of decision 7 and those of the second review | `scope::tests::the_refused_options_are_those_of_node` |
| a sed script that runs a command, or writes or reads a file of its own, is refused | `replay`, 25 |
| a sed script read from a file is refused | `replay`, 5 |
| other sed scripts may run | `replay`, 15 |
| sedScripts reads the arguments as GNU sed and as BSD sed do | `answers::scope_answers_as_node` (sedScripts, sedScriptRefused), `replay`, `random` |
| argumentValues: the word, the value after = of a long flag, every tail of a short flag | `answers::scope_answers_as_node` |
| isPath: a slash, a leading dot or an existing entry, also in a part after = : @ , + or % | folder.js, part trunk: `ksp-base` CASES-engines.md, answers |
| a whole word that names an existing entry is a path, also when no part of it after = : @ , + or % names one | `replay`, 8 |
| after "--", every word is checked whole and as a flag, since "--" may be the value of the flag before it | `replay`, 10 |
| paths inside are allowed: files, folders, patterns, links that resolve inside paths | `replay`, 14 |
| paths outside are refused: another folder, a pattern that does not match, the folder itself, a link out of paths | `replay`, 7 |
| the checks of today come first: link out of the folder, "..", absolute, protect, secret name, ksproxy files | `replay`, 16 |
| patterns: *, **, . and a file entry, with names that start with a dot matched by * and ** | `replay`, 16 |
| covers matches a path or a folder above it, with * inside one part and ** for any number of parts | folder.js, part trunk: `ksp-base` CASES-engines.md, answers |
| letter case of paths follows the system: decide runs the same for macOS and Linux on a path in its own case | `replay`, 4 |
| flag values: after = of a long flag, every tail of a short flag, and every word after -- | `replay`, 13 |
| free words are not checked: a search word, a number, a range, a name that does not exist yet | `replay`, 7 |
| paths with listed rules only limits the wildcard arguments that are paths, and programs are absent | `replay`, 12 |
| a session target edited by hand: programs need a list of paths that is not empty, and only bare names count | `replay`, 10 |
| reviewProblem checks every path of a reviewed command against paths, as it checks protect | folder.js, part trunk: `ksp-base` CASES-engines.md, `a_reviewed_command_stays_inside_the_listed_paths` |
| a reviewed command outside paths is never sent to the reviewer; one inside paths is | `replay`, 2 |
| with review and programs, a listed program that a check refuses is never reviewed, and an unlisted one may be | `replay`, 3 |
| programNames: the base name in lower case and its stem without a version, each also without a leading g, gnu or bsd | `answers::scope_answers_as_node` |
| every program of ACTING_PROGRAMS and ACTING_PREFIXES can act as you, also with a version, in capitals or with a g, gnu or bsd prefix | `scope::tests::every_acting_program_acts_also_in_capitals_with_a_version_or_a_prefix` |
| the programs the second review named, the archive programs, and a hyphenated name by its part before the first "-" can act as you | `answers::scope_answers_as_node` (actingPrograms), `scope::tests::the_acting_programs_are_those_of_node` |
| ruleWarnings adds the warning of decision 6 after the warnings of the rules, naming the programs as listed | `replay`, 6 |
| open names the programs and the paths, before the note on loose secrets | `replay`, 8 |
| record keeps paths and the programs in the session, and forCheck hands them to decide | `replay`, 8 |
| the agent notes show the programs, the paths, the flag rule and the options refused | `replay`, 4 |
| ksproxy check local warns about programs that can act as you, and gives the same answer and reason as a call | `replay`, 15 |
| a call of a listed program runs the program found on the session PATH, in the folder, and a refusal is logged | `replay`, 4 |
| ksproxy start warns about programs that can act as you before UP, names the programs and paths after UP, and records them | `replay`, 9 |
| a target with programs and an empty allow list gets no "allowlist is empty" warning | `replay`, 9 |
| a target with listed rules and no paths or programs behaves and prints as before | `replay`, 4 |

## test/protect-local.test.js

| Case | Covered by |
| --- | --- |
| looksSecret knows the usual names and their exceptions | folder.js, part trunk: `ksp-base` CASES-engines.md, answers |
| a protected path cannot be named, entered or contained | `replay`, 9 |
| paths beside a protected one still work | `replay`, 6 |
| a link does not get around a protected path | `replay`, 4 |
| the refusal names the argument and not the protect list | `replay`, 1 |
| a secret-looking name is refused wherever it is in the path | `replay`, 8 |
| a link to a secret-looking file is judged by where it leads | `replay`, 1 |
| example files and public keys are not secret-looking | `replay`, 2 |
| a folder that only contains a secret-looking name below it is not refused | `replay`, 2 |
| a path written into a rule is the user choice and stays allowed | `replay`, 2 |
| a target without protect has only the name check | `replay`, 3 |
| a protect list that is not usable is ignored entry by entry | folder.js, part trunk: `ksp-base` CASES-engines.md, `protected_and_secret_looking_paths_are_refused` |
| a protected path is compared without regard to letter case on every system | `replay`, 1 |
| the outside-the-folder refusal still comes first | `replay`, 1 |
| a reviewed command cannot name a protected or secret-looking path | folder.js, part trunk: `ksp-base` CASES-engines.md, `protected_and_secret_looking_paths_are_refused` |
| a value glued to a flag is also checked when it names a protect entry that does not exist yet | folder.js, part trunk: `ksp-base` CASES-engines.md, `protected_and_secret_looking_paths_are_refused` |
| a secret-looking word is refused even as a search term | `replay`, 3 |
| valueProblem works out its own scope when none is given | no such form in Rust: `value_problem` takes the scope |

## test/review-local.test.js

| Case | Covered by |
| --- | --- |
| a listed program with simple flags and paths inside the folder may go to the reviewer | `cases::simple_flags_and_paths_inside_go_to_the_reviewer` |
| a program the user did not list is never reviewed | `cases::a_program_that_is_not_listed_is_never_reviewed` |
| a flag that carries a value, and anything that is neither a flag nor a plain value, is refused | `cases::a_flag_with_a_value_is_not_reviewed` |
| a value glued to a flag with letters only looks like a flag and is left to the model | `cases::a_value_glued_to_a_flag_stays_in_the_folder` |
| a value glued to a flag must stay in the folder when it names an entry there | `cases::a_value_glued_to_a_flag_stays_in_the_folder` |
| a target whose folder does not exist is never reviewed | `replay`, 1 |
| a plain argument must stay in the folder | `cases::a_reviewed_argument_stays_in_the_folder` |
| decideLocal carries argv only when the fixed checks pass on a reviewed target | `replay`, 4 |
| an unlisted local command that passes the checks is reviewed and runs when approved | `replay`, 3 |
| a local command that fails a fixed check is refused without a review | `replay`, 19 |
| a reviewer refusal stops a local command | `replay`, 1 |

## test/started.test.js

47 of its tests make no call to the kind local: they are of other kinds and parts.

| Case | Covered by |
| --- | --- |
| a local target cannot reach the folder of the lists | `replay`, 3 |

## test/doctor-hooks-core.test.js

19 of its tests make no call to the kind local: they are of other kinds and parts.

| Case | Covered by |
| --- | --- |
| local doctor: the folder checks pass, and fail when the folder goes or is refused | `replay`, 5 |
| local doctor: a control character in a problem is cleaned | `replay`, 1 |

## test/golden.test.js

3 of its tests make no call to the kind local: they are of other kinds and parts.

| Case | Covered by |
| --- | --- |
| golden: a valid inventory that uses every field of every kind | `replay`, 2 |
| golden: the message for each broken inventory | `replay`, 38 |
| golden: the agent notes for every variant of every kind | `replay`, 3 |
| golden: the decision for a matrix of calls, with review on and off | `replay`, 80 |
| golden: the usage text, ksproxy check, ksproxy status and ksproxy list | `replay`, 25 |

## test/web-state-parts.test.js

Its one use of `kinds/local/` reads the source as text, for the page (part web). No case here.

## test/kinds-contract.test.js

10 of its tests make no call to the kind local: they are of other kinds and parts.

| Case | Covered by |
| --- | --- |
| every built-in kind meets the contract | `replay`, 1 |
| the opening line, the DOWN and UP texts and the session fields are today's, in today's order | `replay`, 1 |
| command gives a program, its arguments and the run options | `replay`, 1 |
| every kind takes block, refuses "any" there, and refuses a blocked call with blocked and no unmatched | `replay`, 5 |

## test/kind-contract.js

| Case | Covered by |
| --- | --- |
| checkKind for the kind local | `contract::the_kind_keeps_the_contract` |
| golden: the definition of `local_exec` and its line in the notes for the agent | `contract::the_tool_and_its_line_are_those_of_the_golden_files` |
