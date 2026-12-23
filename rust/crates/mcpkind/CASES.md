# The cases of the JavaScript tests of the part mcpkind

`answers` means the recorded answers of the Node version (`src/rules/tests.rs` and the like, by module). `random` is `tests/random.rs`: random targets and calls from raw JSON text, decided by Node (`tests/random/decide.mjs`).

## test/mcp-rules.test.js (rules)

| Case | Covered by |
| --- | --- |
| rules: a tool name or an object with tool and arguments; every refusal of the inventory | answers: `the_inventory_checks_answer_as_node` |
| allow: a regex value with a group that turns on the flag i is refused where validateRule refuses it | answers: `the_inventory_checks_answer_as_node`; the engine takes the group (rust/DIFFERENCES.md) |
| pinned arguments: names as in rules, values a string, a number or a boolean | answers: `the_inventory_checks_answer_as_node` |
| readCall: the call is an object of tool and arguments, nothing else | answers: `the_calls_answer_as_node`; `read_call_refuses_what_is_too_deep_or_too_large` |
| decideCall: every rule form and value form, pinned arguments and prototype keys | answers: `the_calls_answer_as_node`, `the_matching_of_rules_answers_as_node`; random |
| sortedJson, describeRule, describeRules and regexWarnings | answers: `the_texts_of_rules_answer_as_node`; `sorted_json_is_cut` |

## test/mcp-block.test.js (rules)

| Case | Covered by |
| --- | --- |
| checkMcpBlock: the forms of an allow rule, and every refusal of the inventory | answers: `the_inventory_checks_answer_as_node` |
| decideCall: a block rule wins over a rule that allows the call and over an empty list; the form checks come first | answers: `the_calls_answer_as_node`; random |
| decideCall: a block rule wins over a pinned argument given another value, judged on the arguments that would be sent | answers: `the_calls_answer_as_node`; random |
| decideCall: the block list sees the pinned arguments added | answers: `the_calls_answer_as_node`; random |
| a block rule matches every call that the same rule matches as an allow rule | random; `a_dead_rule_warning_is_only_given_for_a_rule_that_no_call_passes` |
| which side a block rule takes for each form of an argument | answers: `the_matching_of_rules_answers_as_node`; `a_block_value_is_read_as_a_server_may_read_it` |
| a slow pattern, a value longer than 1000 characters and a pattern that cannot be tried count as matching | `a_block_rule_that_is_too_long_or_cannot_be_tried_counts_as_matching`; answers |
| only narrower (a): without block, or with [], every decision is as before | `a_block_list_only_narrows_what_is_allowed` |
| only narrower (b): with block, a call is refused with the block text or decided as without it | `a_block_list_only_narrows_what_is_allowed` |
| mcpBlockWarnings: the slow values of block rules, then the allow rules a block rule makes dead, only when sure | answers: `the_texts_of_rules_answer_as_node` |
| a dead-rule warning is never given for an allow rule that a call can pass | `a_dead_rule_warning_is_only_given_for_a_rule_that_no_call_passes` |
| blocksTool, exportTools and the kind: a tool that a bare rule blocks is not exported, and the agent is told | answers: `the_matching_of_rules_answers_as_node`; the export and the kind follow |
| forms a block rule does not see | `forms_a_block_rule_does_not_see` |
| list_targets gives block for an mcp target only when its list is not empty | waits for the kind (`record`); `list_targets` is of the part agent |

## test/mcp-rules.test.js (pin, answer, export)

| Case | Covered by |
| --- | --- |
| pinning: every form R10 accepts | `every_form_that_is_accepted`; answers: `pin_problem_answers_as_node`; random: `tests/pin.rs` |
| pinning: every form R10 refuses, failing closed on options it does not know | `every_form_that_is_refused`; answers: `pin_problem_answers_as_node`; random: `tests/pin.rs` |
| answerOf: every part, every failure, isError, and the byte limit | answers: `answer_of_answers_as_node`; `a_cut_never_splits_a_character`; `structured_content_that_is_deep` |
| answerOf: each form of a secret is hidden before a server text is clipped, so the clip never shows a piece of it | answers: `answer_of_answers_as_node`; `a_text_of_the_server_is_hidden_before_it_is_cleaned_and_clipped` |
| exportTools: what a rule names and the server lists, every reason a tool is not exported, and the notes | answers: `the_export_answers_as_node` |
| exportTools: a hidden character in a key or a value of the schema keeps the tool out; description and title are cleaned | answers: `the_export_answers_as_node`; `hidden_characters_are_those_of_node` |
| exportTools: a number of the schema whose decimal text holds a secret is hidden as a text; other values stay as they are | answers: `the_export_answers_as_node` |
| exportTools: a number that JSON rounded is hidden when it equals a secret written as a decimal number | answers: `the_export_answers_as_node` |
| exportTools: a secret number of fewer than 8 characters hides no number by its value, only by its text | answers: `the_export_answers_as_node` |
| exportTools: a number that holds a secret where the schema needs a number is left out with its keyword | answers: `the_export_answers_as_node` |
| exportTools: at most MAX_EXPORTED tools a target, in the order the rules name them | `a_target_exports_at_most_200_tools_in_the_order_of_the_rules` |
| toolsFileText: the pid and start time, each tool with its target, and the budget of a session | `the_tools_file_holds_what_fits_the_budget_of_a_session`; `an_entry_that_keeps_its_list_is_counted_first_and_never_cut` |

## test/mcp-kind.test.js

The cases of `open`, `perform`, `probe`, `close` and `sessionFiles` follow with the client engine.

| Case | Covered by |
| --- | --- |
| validate: a local and a remote target, with their defaults | answers: `validate_answers_as_node`; `a_target_of_a_url_and_of_a_command_is_made_with_its_defaults` |
| validate: every inventory error | answers: `validate_answers_as_node`; `a_url_is_read_as_node_reads_it` |
| the names, the secrets, their hidden forms, the warnings and the agent notes of a target | answers: `what_a_local_target_needs_and_says_answers_as_node`, `the_notes_of_a_target_answer_as_node`, `the_lines_of_a_local_target_answer_as_node`; the part of a url target waits for `checks` |
| checkInput, auditedDetail and detailText: the call of ksproxy check, and what the audit keeps | answers: `the_notes_of_a_target_answer_as_node` |
| ruleWarnings: a url query name or a command word that seems to hold a secret, named by field and index, never the value | answers: `the_lines_of_a_local_target_answer_as_node`; the url part waits for `checks::address_findings` |
| a url with a secret in its path or its query: warnings by place, the record and the opening line without it, answers hide it | waits for `checks::shown_address`, `address_hidden`, `address_findings` |
| a plain env value of a local server that looks like a secret gets a warning by its name, never the value | answers: `the_lines_of_a_local_target_answer_as_node` |
| a local server hides the percent and form forms of a secret, and the token after a scheme word | answers: `what_a_local_target_needs_and_says_answers_as_node` |
| tailLines: secrets hidden again and each line clipped; the engine already dropped a cut secret from the whole text | answers: `the_notes_of_a_target_answer_as_node` |

## Recorded calls where Node's 100 ms ran out

`the_matching_of_rules_answers_as_node` (function `as_node_gives_up`). Node gives up on the slow pattern and counts it as matching, so the call is blocked. The engine of Rust finishes within its 400 ms and finds that the pattern does not match, so `blocked_call` gives no refusal: the allow list then decides (rust/DIFFERENCES.md, `regex(...)` rules). On a machine too slow for that, Rust answers as Node, with "400 ms" in the text. S is `.*.*.*.*.*.*.*.*.*.*.*.*`, `a*N` is N letters `a`.

| Block rule `block[0]` | Call | Node | Rust |
| --- | --- | --- | --- |
| `get {"q":"regex(get Sx)"}` | `get {"q":"get " + a*995}` | blocked: took longer than 100 ms on the argument q | not blocked |
| `x {"k":"regex(Sx)"}` | `x {"k":a*995}` | blocked: took longer than 100 ms on the argument k | not blocked |
| `x {"k":"regex(Sxy?y?...y?)"}` (30 times `y?`) | `x {"k":a*995}` | blocked: took longer than 100 ms on the argument k | not blocked |
| `x {"k":"regex(b)","m":"regex(Sx)"}` | `x {"k":a*1001,"m":a*995}` | blocked: the argument k is longer than 1000 characters | not blocked |
| `x {"m":"regex(Sx)","k":"regex(b)"}` | `x {"k":a*1001,"m":a*995}` | blocked: took longer than 100 ms on the argument m | not blocked |

