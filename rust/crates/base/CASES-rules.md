# Cases of the rule check

Each test of the JavaScript files on `allowlist`, `block`, `spans` and `block-words`, and what covers it in Rust. "answers" is the check against the recorded function (`allowlist::tests::recorded`, `answers_as_node` of the others). "random" is `tests/rules_random.rs`: the same calls as Node, made at random.

| JavaScript | Test | Rust |
| --- | --- | --- |
| test/allowlist.test.js | all 13 | answers: `validateRule`, `matchRule`, `matchRuleDetail`, `tokenizeSshCommand`, `checkRawSshCommand`, `decide`, `describeAllow` |
| test/allowlist-named.test.js | matchWords; matchRuleDetail keeps its result without literal | answers |
| test/allowlist-named.test.js | writtenInPattern (two tests) | answers, random |
| test/allowlist-named.test.js | matchNamed: a regex rule names a word only when ...; each top-level alternative; a place is a whole word; a wildcard of the same alternative; a space counts as an edge; a group that must match; a space with {00}; null when the rule does not match | answers, random (`waysOf`) |
| test/allowlist-named.test.js | matchNamed: the naming of one rule reads at most 60,000 characters | answers, `naming::a_rule_that_is_too_long_to_name_its_words` |
| test/allowlist-named.test.js | matchNamed: a word written more than 64 times | answers |
| test/allowlist-named.test.js | one time guard of 1000 ms; a fired guard names nothing; a naming run that is too slow; the time guard: once it is used up; the refusal names the time guard | `naming::the_time_guard_of_the_naming` |
| test/allowlist-named.test.js | the time guard counts only the naming runs | `naming::the_time_guard_does_not_count_the_checks` |
| test/allowlist-named.test.js | namedInPattern: whether the pattern has a place; its third parameter; its count runs out; an alternative longer than its count | answers; the third parameter is the `None` of the Rust answer |
| test/allowlist-named.test.js | namedInPattern is true for every word that matchNamed names | `naming::every_word_that_a_rule_names_is_named_in_its_pattern`, random |
| test/allowlist-named.test.js | namedInPattern: a source is read once | `naming::readings_of_a_pattern_are_kept` |
| test/allowlist-named.test.js | the ways of a rule are kept for each command | `naming::the_ways_are_kept_for_each_command_and_not_for_the_rule_alone` |
| test/allowlist-named.test.js | a regex rule that runs out of time is noted; decideNamed step 4 | `naming::a_slow_match_is_noted_and_a_long_command_is_named`, `decisions::a_slow_rule_matches_nothing_and_the_refusal_says_so` |
| test/allowlist-named.test.js | decideNamed step 1 | `decisions::any_names_nothing_and_the_check_decides` |
| test/allowlist-named.test.js | decideNamed step 2 | `decisions::a_rule_whose_check_refuses_is_passed_over` |
| test/allowlist-named.test.js | decideNamed step 3 | `decisions::without_a_rule_the_check_with_nothing_named_then_the_refusal_of_decide` |
| test/allowlist-named.test.js | an inner decision that throws | `decisions::an_inner_decision_that_panics_gives_the_state_back` |
| test/allowlist-named.test.js | decideNamed refuses a check result that is not null and not a refusal | the type: a check gives `Option<Refusal>` |
| test/allowlist-named.test.js | decideNamed takes a match of the kind; tries the ways in order | `decisions::a_matcher_of_a_kind`, `decisions::the_ways_of_a_rule_are_tried_in_order` |
| test/allowlist-named.test.js | splitCommand and plainWordsRefusal (three tests) | answers, random |
| test/allowlist-named.test.js | ruleSample; fieldWarnings | answers, `decisions::warnings_of_a_field_of_the_target` |
| test/allowlist-named.test.js | one count for all the naming of one decision | `naming::one_count_for_all_the_naming_of_a_decision`, `naming::what_an_earlier_rule_spent_is_spent` |
| test/allowlist-named.test.js | a rule that matched but was too long to name its words | `naming::a_rule_that_is_too_long_to_name_its_words` |
| test/allowlist-named.test.js | the bound of the naming (nine tests) | answers, random; no run is made for a rule over the count, since `naming_batch` charges first |
| test/allowlist-named.test.js | a decision inside a check shares the count | `naming::a_decision_inside_a_check_shares_the_count_of_the_one_around_it` |
| test/allowlist-named.test.js | runWays (two tests) | answers with the steps, random, `naming::the_work_of_counting_ways_has_a_cap` |
| test/allowlist-named.test.js | a word with a character outside the first plane | answers, random |
| test/allowlist-named.test.js | the command kind allows a flag that its regex rule writes; "the command kind itself" in other tests | for the crate `data` |
| test/block.test.js | no list; the first rule that matches; describeBlock; ruleCovers: the cases of the plan; blockWarnings: slow rules first, no list, two rules with the same text | answers, random |
| test/block.test.js | a regex rule that runs out of time; a slow rule after a rule that matches | `block::a_slow_rule_counts_as_matching_and_the_text_says_why` |
| test/block.test.js | longer than 1000 characters; the length is of the words given | `block::a_regex_rule_is_not_tried_on_a_long_command_and_counts_as_matching` |
| test/block.test.js | a dot also matches a line break | `block::a_dot_also_matches_a_line_break` |
| test/block.test.js | a regex rule that cannot be tried | `block::a_regex_rule_that_cannot_be_tried_counts_as_matching` |
| test/block.test.js | the matcher of a kind gets only word rules; a truthy value matches | `block::the_matcher_of_a_kind_gets_only_word_rules`; the matcher gives a `bool` |
| test/block.test.js | a star is one word; the empty command; a rule that is not a string | `block::stars_and_no_list` (`read_block`) |
| test/block.test.js | block wins, and block only narrows | `block::a_block_list_only_narrows` |
| test/block.test.js | ruleCovers: never yes where ... | `block::covering_is_never_said_wrongly` |
| test/block.test.js | a negative look-around; tokensOf | `block::warnings_with_the_tokens_of_a_kind` |
| test/block.test.js | a refusal of a block is never sent to a reviewer; checkBlock (two tests); list_targets | for `agent`, `checks` and `inventory` |
| test/spans.test.js | marked; markedWith and withAt; readerTrace; refuseMarks; the trace of any | answers, `decisions::traces`, `decisions::an_inner_decision_that_panics_gives_the_state_back` |
| test/spans.test.js | groupPlaces; wordMarks and blockMarks | answers |
| test/spans.test.js | blockRefusal: the trace | `block::the_trace_of_each_way_a_rule_counts_as_matching` |
| test/spans.test.js | commandPlaces, argsPlaces, requestPlaces | answers, random, `spans::a_request_and_its_clips` |
| test/spans.test.js | statementPlaces | answers; the words come from the crate `sql` |
| test/spans.test.js | spansOf (three tests) | `spans::marks_become_spans_of_the_logged_text`, `spans::a_place_that_the_log_does_not_keep_is_dropped`, `spans::no_spans_without_marks_or_places`, random |
| test/spans-corpus.test.js | all 7 | a marked decision against an unmarked one: random asks for both; the corpus itself is of the kinds, for their crates |
| test/rules-syntax.test.js | the 14 tests from `word rules match exactly as before` to `decide picks the first matching rule of either sort`, but for the next line | answers, `decisions::a_command_over_1000_units_matches_no_regex_rule`, `decisions::a_slow_rule_matches_nothing_and_the_refusal_says_so` |
| test/rules-syntax.test.js | caseGroupProblem; validateRule refuses a group with the flag i; an allow rule that a session brings; refused, or matches the same | not ported: the engine here does not miss case (rust/DIFFERENCES.md). `rust/vendor/regress/tests/ksproxy.rs` holds the cases of the engine |
| test/rules-syntax.test.js | the tests that begin with `ssh:` and `kubernetes:` | for the crates `ssh` and `kube` |
| test/command-block.test.js | a regex block rule that surely never matches; every text is true; no warned pattern matches; a control character in a word | `block_words::a_pattern_that_surely_never_matches`, `block_words::no_warned_pattern_matches_a_command`, `block_words::a_control_character_in_a_word_rule`, random |
| test/command-block.test.js, kafka-block, http-block, kube-block, local-block, mcp-block, mongodb-block, redis-block, sql-block, ssh-block, rules-at-kinds, rules-local | the others | of the kinds, for their crates |

Only in Rust: `block::a_fault_of_the_engine_refuses_and_blocks`, `spans::a_list_of_words_that_is_not_of_the_text_is_an_error`, `decisions::repeats_that_share_only_a_character_past_ascii`, `decisions::rules_that_are_too_deep_are_a_plain_mistake`, `decisions::a_word_that_no_reader_gives_is_refused`, `decisions::the_list_of_a_target`, `naming::a_very_long_pattern_ends_in_an_answer` (a stack that ends would end ksproxy).
