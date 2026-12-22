# The cases of the JavaScript tests of the part agent

`answers` is a test against the recorded answers of the Node version, in the file named.

A text that one kind gives (its bullet, its hint, its section of `AGENT.md`, its definition) is written and tested by the part of that kind. Here such a kind is a stand-in that gives the texts of Node.

## test/agent-md-extra.test.js

| Case | Covered by |
| --- | --- |
| mcpConfig names the node binary, the flag and the bin script | `agent_md.rs`: the_config_and_the_commands_answer_as_node |
| claudeCommand gives the line for the default, a project and every project | the same |
| shellWord leaves safe words and quotes the others | the same, and an_empty_word_is_quoted |
| connectHint names the command for the default, a project and every project | the same |
| targets without a description get a plain heading | the heading is the kind's; the whole text: the_guide_answers_as_node |
| targets with a description show it in the heading | the same |
| a cluster with manifest folders lists them | the part kube |
| a cluster without manifest folders says file flags are refused, a down state is reported | the part kube |
| an ssh target with a rule list explains the word rules, "any" does not | the part ssh |
| the kubernetes section lists every output format | the part kube |
| inside a program file there is no script | the_config_and_the_commands_answer_as_node |

## test/local-agent-md.test.js

| Case | Covered by |
| --- | --- |
| the guide names local_exec, the allowed commands and the fixed rules, never the folder | the part local; the whole text: the_guide_answers_as_node |
| a heading without a description is plain, a stray allowOutsidePaths changes nothing | the part local |
| an empty allowlist is described, a folder that is down is reported | the part local |
| the guide and its off-limits list cover all three kinds | the_guide_answers_as_node |

## Beyond the JavaScript tests

| Case | Covered by |
| --- | --- |
| a session file edited by hand: a kind that no list has, targets that are no objects | a_target_of_no_kind_has_no_section |

## test/mcp-direct.test.js: mcp-tools.json (src/session-tools.js)

| Case | Covered by |
| --- | --- |
| the tools of the live session come in the order of the file, with nothing more | `session_tools.rs`: the_tools_come_in_the_order_of_the_file_with_nothing_more |
| a stale file is never used: another pid, another start time | a_stale_file_is_never_used |
| a missing, malformed, oversized or odd file gives no tools | a_missing_malformed_oversized_or_odd_file_gives_no_tools, only_a_regular_file_of_at_most_the_limit_is_read |
| the largest mcp-tools.json that start can write is read whole | only_a_regular_file_of_at_most_the_limit_is_read (the limit itself); what start writes: the part mcpkind |
| the stamp changes when a file is written and when the process ends | the_stamp_changes_with_the_files_and_the_process |
