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

## test/expose.test.js

The tests are in `tests/expose.rs`, with recorded answers (`the_recorded_answers`).

| Case | Covered by |
| --- | --- |
| parseExpose reads a project, a kind of a project and one target | a_project_a_kind_of_a_project_and_one_target_are_read |
| parseExpose takes a kind by its key or by its flag of start | the same |
| parseExpose counts an entry given twice once, however it is written | the same |
| parseExpose names a word that is no kind of target | every_other_form_is_refused |
| parseExpose refuses every other form | the same |
| exposeProblem is null when every entry matches a target | the_first_entry_that_matches_nothing_is_named |
| exposeProblem names the first entry that matches nothing | the same |
| exposedOf is null for a project of which nothing is named | what_of_a_project_is_exposed |
| exposedOf says for each target of a project whether it is named | the same |
| exposedOf with entries null, for --all-projects --all, gives everything | the same |
| countText counts the exposed targets of an inventory and names them | the_exposed_targets_are_counted_and_named |

## A kind of the owner against Node

`own_recorded.rs` plays `own/cases.json.gz`, recorded by `node rust/crates/agent/tests/own/make.mjs`: `AGENT.md`, the tool lists, the calls of `ksproxy mcp`, of a caller of `ksproxy expose`, of `start` (with the reviewer) and of the server of every project, their log lines, and the list of `expose`. The texts that a kind gives are recorded with it.

## test/own-expose.test.js

| Case | Covered by |
| --- | --- |
| a word that could be the name of an own kind is kept until the project is loaded | `expose.rs`: a_word_that_could_be_the_name_of_an_own_kind_is_kept |
| an own kind and its targets are exposed as any other, and command does not hold them | `expose.rs`: an_own_kind_and_its_targets_are_exposed |
| a word that is no kind of the project is named once the project is loaded | `expose.rs`: a_word_that_is_no_kind_of_the_project_is_named |
| expose gives such a word to the usage, and without one says it and gives 2 | the part commands, with `unknown_kind` |

## test/own-tools.test.js

The tests are in `own_kinds.rs`, with a stand-in `command` kind that makes own kinds.

| Case | Covered by |
| --- | --- |
| the tool of an own kind is listed when the inventory has a target of it, with the owner's text | the_tool_of_an_own_kind_is_listed; with the file: the_list_of_ksproxy_mcp_takes_the_own_kinds |
| a caller of expose gets the tool of an own kind only for a target that it may see | the_tool_of_an_own_kind_is_listed |
| a file that cannot be read lists every tool, and the own kinds of the session that runs | a_file_that_cannot_be_read_lists_every_tool |
| a call of an own kind goes to the session that runs it, and is logged with its label | a_call_of_an_own_kind_goes_to_the_session |
| a call of a target that is being connected again is refused | a_call_of_a_target_that_is_being_connected_again |
| a session without the kind knows no tool of it, and no session says how to start one | a_session_without_the_kind_knows_no_tool |
| a caller of expose that sees no target of an own kind gets an unknown tool, and the log says so | a_caller_of_expose_that_sees_no_target |
| an own target has its recorded state while start answers, and its kinds come from the session | an_own_target_has_its_recorded_state |
| start runs and refuses a call of an own kind with the kinds that it holds | `answer_call` takes `BrokerContext.kinds`, as for every brokered kind: `tools_broker` |
| a reviewer is asked about a call of an own kind, under the name of the kind | the same |
| AGENT.md has the section, the tool line and the cut hint of an own kind | agent_md_has_the_section |
| the server of every project lists one tool for a name, with each text when two projects differ | the_server_of_every_project_lists_one_tool_for_a_name |
| the server of every project takes the own kinds of a session whose file cannot be read, and routes by the name | the_server_of_every_project_takes_the_own_kinds_of_a_session |

## test/expose-filter.test.js

The tests are in `tests/expose_filter.rs`. Random calls with `only` against Node: `tools_diff`.

| Case | Covered by |
| --- | --- |
| a tool of a kind is listed only when a target of that kind is exposed, also for the kinds always listed | a_tool_of_a_kind_is_listed_only_when_a_target_of_it_is_exposed |
| directTools gives the tools of the exposed mcp targets only | the_direct_tools_are_those_of_the_exposed_mcp_targets |
| an inventory that cannot be read lists what is certain and nothing of a hidden target | a_backend_of_one_project_passes_what_is_exposed_to_its_list_and_calls |
| list_targets shows the exposed targets only | list_targets_shows_the_exposed_targets_only |
| oneProject passes only to every call, and handleMessage answers with it | a_backend_of_one_project_passes_what_is_exposed_to_its_list_and_calls |
| ${what} that is not exposed gets the answer of an unknown name | a_target_that_is_not_exposed_gets_the_answer_of_an_unknown_name |
| ${what} that is not exposed and a name that no target has get the same answer to wrong arguments | the same |
| a hidden target is answered with the view of the caller | the same |
| a name that no target has keeps the short reason of an unknown target | the same |
| without only, every target answers as before | the same |
| a direct tool of an mcp target that is not exposed is an unknown tool, and the log says why | a_direct_tool_of_a_target_that_is_not_exposed_is_an_unknown_tool_and_logged |
| a direct tool of an exposed mcp target goes to start as before | the same |
| the paths of a target that is not exposed are still scrubbed from an answer | the_folders_of_a_target_that_is_not_exposed_are_still_replaced_in_an_answer |
| the folder of a local target that is not exposed is still out of PATH | the part local, which gets the whole session: `only` is asked about names alone |

`test/expose-command.test.js` and `test/expose-run.test.js` are runs of `ksproxy expose`: the part commands. The key file of a listener: the_key_file_of_a_listener_is_off_limits_to_every_target.

## test/review-hook-order.test.js

| Case | Covered by |
| --- | --- |
| the kind's word check is asked before its own notForReview | `tools_answers`: the_word_check_of_a_kind_comes_after_those_of_every_kind_and_before_its_own |
| the checks every kind gets come before the kind's word check | `tools_answers`: the_word_check_of_a_kind_comes_after_those_of_every_kind_and_before_its_own |

## test/hidden-forms.test.js

| Case | Covered by |
| --- | --- |
| http: the base64 credential that the read limit cuts is never shown in part | `tools_broker`: no_piece_of_a_form_gets_out_wherever_the_stream_is_cut; the form itself: the part of the kind |
| http: the base64 credential that crosses the visible limit is hidden whole before the cut | `tools_broker`: no_piece_of_a_form_gets_out_wherever_the_stream_is_cut; the form itself: the part of the kind |
| http kinds: a credential with spaces at its ends is hidden in the form the server shows back | the forms: `http::auth` of `ksp-base` (the_forms_to_hide_hold_the_secret_as_it_is_sent_and_as_a_body_shows_it); hiding them: `tools_broker`: no_piece_of_a_form |
| http kinds: a basic user name and password with spaces at their ends are hidden when a server trims them | the forms: `http::auth` of `ksp-base` (the_forms_to_hide_hold_the_secret_as_it_is_sent_and_as_a_body_shows_it); hiding them: `tools_broker`: no_piece_of_a_form |
| redis: a reply over the read limit gives the same answer whatever the length of the password | `tools_broker`: a_reply_that_the_kind_cut_off_reads_the_same_whatever_the_length_of_the_password |
| redis: the escaped password past the read limit or across the visible limit is never shown in part | `tools_broker`: no_piece_of_a_form_gets_out_wherever_the_stream_is_cut; the form itself: the part of the kind |
| mongodb: the decoded password past the read limit or across the visible limit is never shown in part | `tools_broker`: no_piece_of_a_form_gets_out_wherever_the_stream_is_cut; the form itself: the part of the kind |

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

## The tools (src/tools.js)

`tools_diff` is `tests/tools_diff.rs`: random calls of `callTool` and `answerCall` with two test kinds, the answer and the log against Node (`tests/diff/make.mjs`). `tools_calls`, `tools_broker` and `tools_answers` are the files of those names. What a case asserts of one kind (its words, its program, its environment) is that kind's part.

The calls of the JavaScript tests of `tools.js` are not recorded and replayed: they run the programs and decide with the rules of the real kinds, which this crate does not have.

## test/tools.test.js

| Case | Covered by |
| --- | --- |
| TOOLS lists the four tools | `tools_answers`: toolDefinitions |
| list_targets shows state and rules but no host, socket or port | `tools_diff` (list_targets) |
| list_targets of one project gives this text, byte for byte | `tools_diff` (list_targets) |
| ssh_exec runs an allowed command | the part ssh, the part kube; the answer and the log around it: `tools_diff` |
| ssh_exec allows a rule with a wildcard | the part ssh, the part kube; the answer and the log around it: `tools_diff` |
| ssh_exec refuses a command not on the list | the part ssh, the part kube; the answer and the log around it: `tools_diff` |
| ssh_exec refuses shell syntax | the part ssh, the part kube; the answer and the log around it: `tools_diff` |
| ssh_exec reports a non-zero exit with stderr | the part ssh, the part kube; the answer and the log around it: `tools_diff` |
| ssh_exec times out | `tools_calls`: a_program_that_runs_out_of_time |
| ssh_exec on an "any" target passes the raw command | the part ssh, the part kube; the answer and the log around it: `tools_diff` |
| ssh_exec on an "any" target still refuses a leading dash | the part ssh, the part kube; the answer and the log around it: `tools_diff` |
| ssh_exec with an unknown server lists the open ones | `tools_diff` |
| ssh_exec with a cluster name is the wrong kind | `tools_diff` |
| kubectl with a server name is the wrong kind | `tools_diff` |
| invalid arguments are rejected | `tools_diff` |
| kubectl runs an allowed command against the session kubeconfig | the part ssh, the part kube; the answer and the log around it: `tools_diff` |
| kubectl refuses secrets | the part ssh, the part kube; the answer and the log around it: `tools_diff` |
| kubectl refuses by allowlist | the part ssh, the part kube; the answer and the log around it: `tools_diff` |
| kubectl refuses identity flags | the part ssh, the part kube; the answer and the log around it: `tools_diff` |
| audit.log has one line per call, including invalid and unknown-target ones | `tools_diff` |
| refusal text names the target | `tools_diff` |
| an overlong unknown target name is cut to 64 characters in the audit log | `tools_diff` |
| a 1 MB command and a 1 MB cluster name stay small in the audit log and the result | `tools_diff` |
| no session gives the NO_SESSION answer | `tools_diff` |
| a session with a dead pid is no session | `tools_diff` |
| an unknown tool | `tools_diff` |
| callTool never throws on malformed input | `tools_diff` |
| ssh_exec does not pass SSH_AUTH_SOCK to the child | the part ssh, the part kube (`command`) |
| kubectl child gets a minimal environment with KUBERC off | the part ssh, the part kube (`command`) |
| ssh child gets a minimal environment | the part ssh, the part kube (`command`) |
| kubectl sets KUBECONFIG to the session kubeconfig | the part ssh, the part kube (`command`) |
| scrubOutput hides the state dir and every proxy port | `tools_answers`: the_scrub_answers_as_node |
| scrubOutput also hides the realpath form of the state dir | `tools_answers`: the_scrub_answers_as_node |
| scrubOutput of a project hides the root state folder, every project included, also by its real path | `tools_answers`: the_scrub_answers_as_node |
| ssh_exec output is scrubbed of the state dir | `tools_diff` |
| a refused call is logged with event, kind and a short reason, and the agent still gets the long one | `tools_diff` |
| invalid arguments and unknown targets get their own short reasons | `tools_diff` |
| decideSsh and decideKube pass the short reason through | the part ssh, the part kube; the answer and the log around it: `tools_diff` |
| an allowed call is logged with spawnError null, kind and sizes | `tools_diff` |
| a call whose program cannot start is logged with the spawn error | `tools_diff` (a program that is not there) |
| list_targets with a live session appends a list entry | `tools_calls`: list_targets_logs_one_entry |
| list_targets without a session writes nothing | `tools_calls`: list_targets_logs_one_entry_and_nothing_without_a_session |

## test/tools-extra.test.js

| Case | Covered by |
| --- | --- |
| targetState reports a Kubernetes target as down when its proxy port is closed | the part kube, the part ssh (`state`) |
| decideSsh refuses a command that is not a string, and lets other failures through | the part ssh, the part kube |
| decideKube works for a target without manifestRoots | the part ssh, the part kube |
| scrubOutput works for a session that has no target list | `tools_answers` |
| output over the size limit is cut, says how much near the top, and shows its end | `tools_diff`; `tools_broker`: no_piece_of_a_secret |
| a path that crosses the visible limit is replaced whole before the output is cut | `tools_diff`; `tools_broker`: no_piece_of_a_secret |
| a path that straddles the visible end of a stream that reached the read limit is never shown in part | `tools_diff`; `tools_broker`: no_piece_of_a_secret |
| output just under the visible limit after scrubbing is shown whole and not marked as cut | `tools_diff`; `tools_broker`: no_piece_of_a_secret |
| a call whose output cannot be scrubbed is still audited as run, and the agent gets no output | `tools_broker`: a_session_whose_scrub_fails |
| a target name that cannot be printed is refused and logged as unprintable | `tools_diff` |
| an unknown cluster says that no clusters are open when there are none | `tools_diff` |
| with a view the answer for an unknown target shows its names, and the log keeps the short ones | `tools_diff` (`project`); `tools_calls`: a_view_shows_its_names |
| with a view the answer without a live session is its text, for every tool | `tools_diff` (`project`); `tools_calls`: a_view_shows_its_names |
| a view changes no other answer: an allowed call, a refusal, wrong arguments, the list and an unknown tool | `tools_diff` (`project`); `tools_calls`: a_view_shows_its_names |
| an internal failure is reported as an internal error | `tools_calls`: a_project_name_that_breaks_the_rule |
| a log that cannot be written is reported on stderr and the call still succeeds | `tools_calls`: a_log_that_cannot_be_written |
| the MCP side never creates the logs folder: a missing one is reported and the call still succeeds | `tools_calls`: a_log_that_cannot_be_written |
| targetState reports an ssh target as down when its control socket is gone, and up when it is there | the part kube, the part ssh (`state`) |

## test/review-tools.test.js

| Case | Covered by |
| --- | --- |
| READ_VERBS holds the read verbs only | the part kube; the way to the reviewer: `tools_answers` |
| decideSsh and decideKube carry the checked argument list on an unmatched refusal only | the part kube; the way to the reviewer: `tools_answers` |
| a command that matches a rule runs without a review | `tools_diff` |
| an unlisted ssh command approved by the reviewer runs, and the log says who decided | `tools_calls`: the_reviewer_is_asked; `tools_diff` |
| a reviewer refusal is a refusal, and the agent does not get the model reason | `tools_diff` |
| only a reply with allowed exactly true approves | `tools_diff` |
| a reviewer approval is not shown to the agent beyond the command output | `tools_calls`: the_reviewer_is_asked; `tools_diff` |
| a target without review is never sent to the reviewer | `tools_diff` |
| an empty allowlist on a reviewed target still goes through the reviewer | `tools_diff` |
| shell syntax is refused before any review | `tools_diff` |
| an unlisted read verb on a cluster is reviewed with its arguments | the part kube; the way to the reviewer: `tools_answers` |
| a write verb and a fixed refusal on a cluster are never reviewed | the part kube; the way to the reviewer: `tools_answers` |
| list_targets marks reviewed targets only | `tools_diff` |
| without an injected reviewer the real client is used and a missing socket means refused | `tools_calls`: the_reviewer_is_asked; `tools_diff` |
| words that leave room for injection are never sent to the reviewer, and the agent is told why | `tools_answers` |
| an ssh command the remote shell would read differently is never sent to the reviewer | the part ssh; `tools_answers` |
| a write verb on a reviewed cluster is refused with the reason it was not reviewed | the part kube; the way to the reviewer: `tools_answers` |
| a reviewer that throws is refused as not available, audited, and says nothing about the error | `tools_diff` |
| a review socket path that is too long is refused as not available, audited | `tools_calls`: a_review_socket_path_that_is_too_long_refuses |
| reviewWordsProblem checks every kind, and ssh for what a login shell reads | `tools_answers` |
| reviewRoute says where a refused command goes | `tools_answers` |

## test/reconnect-agent.test.js

| Case | Covered by |
| --- | --- |
| CONNECTING_WHY is the fixed text | `tools_broker`: a_call_that_was_approved_after_the_stop_or_the_cut |
| an ssh call is refused while its target is connecting, and nothing is run or asked | `tools_diff` |
| a tool TARGET__TOOL of mcp-tools.json is refused likewise, without a connection to the call socket | `tools_calls`: a_target_that_is_connecting_refuses_its_direct_tool |
| a record that is up is untouched: the call runs as it does today | `tools_diff` |
| the listener of expose gives the same refusal | the part wire and the part commands; `targetState`: `tools_calls` |
| list_targets and status show connecting, and status exits 1 | the part wire and the part commands; `targetState`: `tools_calls` |
| a target of a kind whose state is asked from its own connection is shown connecting before the kind is asked | `tools_calls`: a_brokered_record_is_up_only_while |
| a brokered record that says connecting is connecting also when no call service listens | `tools_calls`: a_brokered_record_is_up_only_while |
| status lists a selected target that is not open, in the order of the selection | the part wire and the part commands; `targetState`: `tools_calls` |
| a selected target that has no record is skipped, also when it is being connected | `tools_diff` |
| a repeated kind and name in selected prints one line, the first | `tools_diff` |
| two records of one kind and name: the first has the place of the selection, the other comes last | `tools_diff` |
| a long selection is read at once | `tools_diff` |
| a record that selected does not name is listed after the ones that it names | `tools_diff` |
| a session without a usable selected prints the lines of today | `tools_diff` |
| list_targets of ksproxy mcp never shows a skipped target | `tools_diff` (list_targets) |

## test/jumps-tools.test.js

| Case | Covered by |
| --- | --- |
| one jump puts the fixed prefix before the command | the part ssh |
| two jumps nest in order | the part ssh |
| words that look like options land after the fixed "--" of the last hop | the part ssh |
| extra words from a "..." rule come after the command | the part ssh |
| a word that zsh may rewrite is refused and nothing runs | the part ssh |
| allow "any" in the session is refused and nothing runs | the part ssh |
| jumps that cannot be used are refused and the ssh program is never started | the part ssh |
| these refusals carry neither unmatched nor argv | the part ssh |
| the decision carries the prefix only for a target with jumps | the part ssh |
| a target without jumps sends exactly the old command | the part ssh |
| a call approved by the reviewer runs with the prefix | the part ssh (the prefix); the review and the log: `tools_diff` |
| a command with a word zsh may rewrite is never sent to the reviewer | the part ssh |
| a command the reviewer refuses does not run | the part ssh (the prefix); the review and the log: `tools_diff` |
| list_targets and the usual refusals show no part of the jump text | the part ssh (the prefix); the review and the log: `tools_diff` |
| the audit entry holds the agent command and nothing of the jump | the part ssh (the prefix); the review and the log: `tools_diff` |

## test/output-limit.test.js

| Case | Covered by |
| --- | --- |
| outputKiB takes an integer from 256 to 4096 and gives 256 for anything else | `ksp-base` (checks) |
| every kind accepts maxOutputKiB the same way and keeps it on the target | the parts of the kinds and inventory |
| the inventory refuses a maxOutputKiB that is not an integer from 256 to 4096 | the parts of the kinds and inventory |
| a raised target gives perform its own read limit, and a default target the one it always had | `tools_broker`: perform_gets_the_read_limit |
| brokered: output between 256 KiB and the raised limit comes back whole | `tools_diff` |
| brokered: output over the raised limit is cut there, with no end part | `tools_diff` |
| brokered: a secret cut by the raised read limit is never shown in part | `tools_broker`: no_piece_of_a_secret; `tools_diff` |
| brokered: a secret that crosses the raised visible limit is hidden whole before the cut | `tools_broker`: no_piece_of_a_secret; `tools_diff` |
| brokered: a default target cuts at 256 KiB as before | `tools_diff` |
| an answer at the largest setting passes the broker whole, without halving | `tools_broker`: an_answer_that_would_be_too_long |
| at the largest setting, an answer of control characters is halved as one at the default is | `tools_broker`: an_answer_that_would_be_too_long |
| ssh: output between 256 KiB and the raised limit comes back whole | `tools_diff` |
| ssh: output over the raised limit is cut there, its end part included | `tools_diff` |
| ssh: a path that crosses the raised visible limit is replaced whole before the cut | `tools_diff` |
| ssh: a path cut by the raised read limit is never shown in part | `tools_diff` |
| ssh: a default target, and one whose session file was given a larger limit by hand, cut at 256 KiB | `tools_diff` |
| list_targets names a raised limit in one short phrase, and nothing for the default | `tools_diff` (list_targets) |
| AGENT.md names a raised limit under its target, and nothing for the default | `agent_md.rs` |

## test/local-tools.test.js

| Case | Covered by |
| --- | --- |
| TOOLS has local_exec with target, command and timeout_seconds | the part local; `tools_diff` |
| list_targets shows a local target without its folder or PATH | the part local; `tools_diff` |
| an allowed command runs in the target folder, and the folder is not shown in the output | the part local |
| the child gets the minimal environment and the PATH recorded in the session, nothing else | the part local |
| a bare program name is found through the PATH recorded in the session, not the PATH of the MCP server | the part local |
| a session without a recorded PATH falls back to a fixed system PATH | the part local |
| arguments reach the program byte for byte, with no shell in between | the part local |
| shell syntax is refused before anything runs | the part local |
| a refusal names the target, gives the long reason to the agent and is audited with kind loc | random calls of `tools_diff`, the case is not named |
| ksproxy files are refused with their own reason and never run | the part local |
| an allowed call is audited with kind loc, the command and the run details | random calls of `tools_diff`, the case is not named |
| a non-zero exit is an error result with stderr | random calls of `tools_diff`, the case is not named |
| a command that runs out of time is reported and stopped | `tools_calls`: a_program_that_runs_out_of_time |
| a program that cannot start is reported and audited with the spawn error | random calls of `tools_diff`, the case is not named |
| a working folder that is gone makes the program fail to start, and the state says down | the part local |
| unknown target, the name of another kind, and bad arguments | random calls of `tools_diff`, the case is not named |
| a local call with no live session gets the usual answer | random calls of `tools_diff`, the case is not named |
| the folder is hidden in output by its configured and real path, but a folder of / is left alone | `tools_answers`: the_scrub; `tools_diff` |
| the state folder is still hidden in local output | `tools_answers`: the_scrub; `tools_diff` |
| targetState: up for a folder, down for a missing folder and for a file | the part local |

## test/local-pseudo.test.js

| Case | Covered by |
| --- | --- |
| valueProblem: a link to a /dev file is refused as a system link | the part local (`src/kinds/local/`) |
| valueProblem: a link to a directory link that leads to /dev is refused as a system link | the part local (`src/kinds/local/`) |
| valueProblem: a link whose text is /proc/self/cwd/x or /sys/x is refused on any platform | the part local (`src/kinds/local/`) |
| valueProblem: ordinary links, links through /tmp and look-alike names are not flagged | the part local (`src/kinds/local/`) |
| crossesPseudoFs: the pseudo roots themselves are not links, a link to the root is | the part local (`src/kinds/local/`) |
| crossesPseudoFs: a readlink that throws counts as crossing | the part local (`src/kinds/local/`) |
| crossesPseudoFs: a chain of more than 40 links counts as crossing, a short chain does not | the part local (`src/kinds/local/`) |
| crossesPseudoFs: a path that does not exist is not flagged | the part local (`src/kinds/local/`) |
| localFolderProblem: a folder that is itself a link into /dev cannot be resolved | the part local (`src/kinds/local/`) |
| valueProblem: the joined path uses the real folder, so a long alias cannot make it exceed the cap | the part local (`src/kinds/local/`) |

## test/cut-help.test.js

| Case | Covered by |
| --- | --- |
| sizeText gives bytes below 1 KiB, one decimal below 10 of a unit, and no decimal from 10 up | `ksp-base` (text, exec) |
| run keeps the last tailBytes bytes of each stream, whatever maxBytes kept, and none without tailBytes | `ksp-base` (text, exec) |
| ssh: a short answer is the same as before, byte for byte | random calls of `tools_diff`, the case is not named |
| ssh: a cut stream says how much it shows of its total near the top, then shows its first part, a marker and its last lines | random calls of `tools_diff`, the case is not named |
| ssh: two cut streams give two cut lines and one hint | random calls of `tools_diff`, the case is not named |
| ssh: a stream between the visible and the read limit shows its end without repeating a line of its first part | random calls of `tools_diff`, the case is not named |
| ssh: a program that timed out still says how much of its output it shows | random calls of `tools_diff`, the case is not named |
| ssh: a path that the start of the kept end cuts is never shown in part, with lines after it | random calls of `tools_diff`, the case is not named |
| ssh: without a newline, a path cut by the start of the kept end is dropped with the margin, and the rest is shown | random calls of `tools_diff`, the case is not named |
| ssh: wherever a path lies in the kept end, the end part is the last 16 KiB of the scrubbed stream, with no piece of it | random calls of `tools_diff`, the case is not named |
| ssh: when the scrub takes more than 4 KiB out of the kept bytes, there is no end part | random calls of `tools_diff`, the case is not named |
| ssh: the end part is the last 16 KiB once scrubbed, so what it shows does not tell the length of a path | random calls of `tools_diff`, the case is not named |
| ssh: without a newline, the end part starts at a whole character, wherever the cut falls in one of 2 bytes | random calls of `tools_diff`, the case is not named |
| brokered: a stream stopped at the read limit says where, with the default words and no hint, and has no end part | random calls of `tools_diff`, the case is not named |
| brokered: the kind gives its hint; the other stream of the stopped program loses its end too | random calls of `tools_diff`, the case is not named |
| brokered: a reader that stopped before anything could be shown still gives the line for stdout | random calls of `tools_diff`, the case is not named |
| brokered: a secret in a whole stream past the visible limit is hidden, and only the first 256 KiB are shown | `tools_broker`: no_piece_of_a_secret; `tools_diff` |
| brokered: where a secret lies past the visible limit does not change the answer, so calls cannot count its length | `tools_broker`: no_piece_of_a_secret; `tools_diff` |
| brokered: a stream past the visible limit gives the same answer whatever the length of a secret after it | `tools_broker`: no_piece_of_a_secret; `tools_diff` |
| brokered: a stream stopped at the read limit shows the whole visible limit, whatever hiding took out of it | random calls of `tools_diff`, the case is not named |
| brokered: a path that the read limit cut is dropped from a stopped stream, which needs no margin for it | random calls of `tools_diff`, the case is not named |
| brokered: a stream that hiding makes longer than the visible limit shows its first 256 KiB once hidden | `tools_broker`: no_piece_of_a_secret; `tools_diff` |
| brokered: a private key that the end of the stream cut shows no line of it, after one long line | `tools_broker`: no_piece_of_a_secret; `tools_diff` |
| brokered: a long secret that the end of the stream cut shows no piece, and what is left out grows with it | `tools_broker`: no_piece_of_a_secret; `tools_diff` |
| brokered: a stream past the visible limit that ends in white space shows its first 256 KiB, however much of it | random calls of `tools_diff`, the case is not named |
| brokered: how much hiding and the scrub take out of a stream past the visible limit never changes its answer | random calls of `tools_diff`, the case is not named |
| brokered: the answer of a cut stream is the same whatever the length of a secret in it | `tools_broker`: no_piece_of_a_secret; `tools_diff` |
| ssh: the sizes of a cut answer are rounded, so that one call does not tell the length of a path that was scrubbed | random calls of `tools_diff`, the case is not named |
| brokered: after halving, a stopped stream says how much it shows, and so does the stream beside it, which lost its end | `tools_broker`: an_answer_that_would_be_too_long |
| brokered: a stream that hiding makes longer than the visible limit is cut once hidden | `tools_broker`: no_piece_of_a_secret; `tools_diff` |
| ssh: a path that a child of the program was writing when the grace period ended is never shown in part | random calls of `tools_diff`, the case is not named |
| ssh: a path that the end of a timed-out call cut is never shown in part, in a long stream or a short one | random calls of `tools_diff`, the case is not named |
| brokered: a path that the end of a broken or timed-out stream cut is never shown in part; a stream that ended keeps its end | random calls of `tools_diff`, the case is not named |
| brokered: trailing spaces do not change the answer of a stream past the visible limit, so their count tells no length of a secret | `tools_broker`: no_piece_of_a_secret; `tools_diff` |
| brokered: a hidden text with a lone surrogate is hidden before the stream goes through UTF-8 | `tools_broker`: no_piece_of_a_secret; `tools_diff` |
| dropCutFolder drops a last piece that starts a folder of the scrub, ignoring case where the scrub does | `tools_answers` |
| brokered: halving keeps the line of a stream past the visible limit, and keeps the stream within the smaller budget | `tools_broker`: an_answer_that_would_be_too_long |
| every kind has the hint of the design, and no kind has words of its own for a cut line | the parts of the kinds |
| AGENT.md says how output is cut and gives the hint of each kind of the session once, with the tools that share it | `agent_md.rs` |

## test/cut-leaks.test.js

| Case | Covered by |
| --- | --- |
| a stream that ended on its own keeps its end, so a guess at its end tells nothing about a secret | `tools_diff`; `tools_broker`: no_piece_of_a_secret |
| a whole secret at the end of a stream is hidden, also when its end is the same as its start | `tools_diff`; `tools_broker`: no_piece_of_a_secret |
| a stream that did not end on its own is cut after the last newline at least 1 KiB before its end | `tools_diff`; `tools_broker`: no_piece_of_a_secret |
| a secret that the end of a stream cut shows no piece, wherever the cut falls and whatever comes before | `tools_diff`; `tools_broker`: no_piece_of_a_secret |
| where a stream that did not end on its own is cut does not depend on the length of a secret in it | `tools_diff`; `tools_broker`: no_piece_of_a_secret |
| what is left out is 1 KiB for hidden texts of up to 128 characters, then 8 KiB for each 1024 characters of the longest | `tools_diff`; `tools_broker`: no_piece_of_a_secret |
| a cut piece of a secret that holds shorter hidden texts, which hiding makes longer, is still left out whole | `tools_diff`; `tools_broker`: no_piece_of_a_secret |
| a private key that the end of a stream cut shows none of its lines | `tools_diff`; `tools_broker`: no_piece_of_a_secret |
| a stream longer than the visible limit once cleaned looks the same whether or not the read limit stopped it | `tools_diff`; `tools_broker`: no_piece_of_a_secret |
| the read limit grows with what is left out, so a long hidden text of the target does not bring the switch back | `tools_broker`: perform_gets_the_read_limit |
| the text of a kind about why a call stopped, marked ownStderr, is shown whole beside a stream that lost its end | `tools_broker`: a_text_of_the_kind_about_a_stopped_call |
| a long stream that did not end on its own shows the visible limit, wherever its newlines and a secret lie | `tools_diff`; `tools_broker`: no_piece_of_a_secret |
| a path of the session that crosses the visible limit is not shown in part, and a guess there is not dropped | `tools_diff`; `tools_broker`: no_piece_of_a_secret |
| how much the scrub takes out of a stream that the read limit stopped does not decide what is shown | `tools_diff`; `tools_broker`: no_piece_of_a_secret |
| a hidden text that is a piece of the word hidden does not make the text grow twice | `tools_diff`; `tools_broker`: no_piece_of_a_secret |
| a stream that the read limit stopped, from which hiding took almost all of the margin, shows no piece of a secret | `tools_diff`; `tools_broker`: no_piece_of_a_secret |
| halving an answer keeps the line of a cut stream and adds how much it shows | `tools_broker`: an_answer_that_would_be_too_long |
| both streams of a call that did not end on its own lose their end, each with its own line | `tools_diff`; `tools_broker`: no_piece_of_a_secret |
| every place that a hidden text covers is hidden, also where two overlap, whatever their length or characters | `tools_diff`; `tools_broker`: no_piece_of_a_secret |

## test/cut-secret.test.js

| Case | Covered by |
| --- | --- |
| a bearer token cut by the time limit of the call shows no part | `tools_broker`: no_piece_of_a_secret; the service that breaks off is the part http |
| a bearer token cut by a broken stream shows no part | `tools_broker`: no_piece_of_a_secret; the service that breaks off is the part http |
| a token cut by the read limit shows no part | `tools_broker`: no_piece_of_a_secret; the service that breaks off is the part http |
| a token that the server puts in its content type is hidden whole, wherever it lies | `tools_broker`: no_piece_of_a_secret; the service that breaks off is the part http |

## test/broker-core.test.js

| Case | Covered by |
| --- | --- |
| perform gets room past the visible limit for a path, the same whatever the secrets | `tools_broker`: perform_gets_the_read_limit |
| the forms a kind gives are hidden with the values, leave the read limit as it is, and never reach the log | `tools_broker`: perform_gets_the_read_limit |
| the texts a kind names in hiddenNow at the call are hidden too, after hiddenForms, and never reach the log | `tools_diff` |
| a text that hiddenNow gains while perform runs, such as a token renewed for the call, is hidden in its answer | `tools_broker`: a_text_that_the_kind_learns_during_the_call |
| the read limit after a call stays the one perform was given, also when the call added a long hidden text | `tools_broker`: perform_gets_the_read_limit |
| a kind whose hiddenForms throws refuses the call without running it | cannot be: `hidden_forms` of Rust gives a list; a panic of a kind is in `perform` only |
| a secret cut by the limit of perform is never shown in part | `tools_broker`: no_piece_of_a_secret; `tools_diff` |
| a secret that crosses the visible limit is hidden whole before the cut, and nothing of the end is shown | `tools_broker`: no_piece_of_a_secret; `tools_diff` |
| hiding many secrets cannot pull a cut one into view | `tools_broker`: no_piece_of_a_secret; `tools_diff` |
| a secret wholly past the visible limit never appears, and nothing of the end is shown | `tools_broker`: no_piece_of_a_secret; `tools_diff` |
| output within the limit is not marked, and a kind that says it cut is | `tools_broker`: no_piece_of_a_secret; `tools_diff` |
| a secret cut by a time limit or a broken stream, not by the read limit, is never shown in part | `tools_broker`: perform_gets_the_read_limit |
| a stream that ended keeps its end even when it starts a hidden text, and a cut one loses its last 1 KiB | `tools_broker`: no_piece_of_a_secret; `tools_diff` |
| a cut secret that a shorter hidden text overlaps, or that ends in a cut character, is never shown in part | `tools_broker`: no_piece_of_a_secret; `tools_diff` |
| a path that straddles the visible end of a stream that reached the read limit is never shown in part | `tools_broker`: perform_gets_the_read_limit |
| a call whose output cannot be hidden or scrubbed is still audited as run, and the agent gets no output | `tools_broker`: a_session_whose_scrub_fails |
| the command engine: a secret at the limit of perform or at the visible limit is never shown in part | `ksp-base` (command, allowlist) |
| the command engine: a path that a child of the client was writing when the grace period ended is never shown in part | `ksp-base` (command, allowlist) |
| a regex rule that runs out of time refuses the call, and the agent and the log are told why | `ksp-base` (command, allowlist) |
| a call whose escaped answer would be too large is still told it ran, with less of its output | `tools_broker`: an_answer_that_would_be_too_long |
| a call that the reviewer approves after the session stopped is not run | `tools_broker`: a_call_that_was_approved_after_the_stop_or_the_cut |
| a call whose entry a reconnect cut while the reviewer was asked is refused as reconnecting, and is not run | `tools_broker`: a_call_that_was_approved_after_the_stop_or_the_cut |
| a call whose audited form cannot be made is refused and still audited | cannot be: `audited_detail` of Rust does not fail |

## test/broker-mcp-audit.test.js

| Case | Covered by |
| --- | --- |
| the refusals ksproxy mcp makes itself for a brokered kind are audited once, by mcp; a forwarded call once, by start | `tools_calls`: a_brokered_call_goes_to_the_session; `tools_diff` |
| a call socket path that cannot be used is refused and audited by mcp | `tools_calls`: a_call_socket_path_that_cannot_be_used |
| a call too large to send never reaches start, so mcp refuses and audits it, once | `tools_calls`: a_call_that_start_never_runs_is_logged_here; when start does not read a call: the part wire |
| a session whose call socket is missing never sees the call, so mcp refuses and audits it | `tools_calls`: a_call_that_start_never_runs_is_logged_here; when start does not read a call: the part wire |
| a 65th call while 64 run is dropped unread by start, so mcp refuses and audits it; every call is audited once | `tools_calls`: a_call_that_start_never_runs_is_logged_here; when start does not read a call: the part wire |
| an entry without --all-projects waits for start as long as ever: the limit of the call and 75 s, and 70 s for the reviewer | `tools_calls`: a_brokered_call_goes_to_the_session |
| a caller that leaves during a call of start does not end it: start writes its one entry, and mcp none | the part wire |
| a caller that leaves before start has read its call, or while the reviewer is asked, is audited by mcp | `tools_calls`: a_call_that_start_never_runs_is_logged_here; when start does not read a call: the part wire |
| checkSecretVariable checks the name of any variable that holds a secret, with the field in the message | `ksp-base` (checks) |
| a call whose audited form cannot be made is refused and still audited by mcp, with no error text | cannot be: `audited_detail` of Rust does not fail |


## The protocol (src/mcp.js)

`mcp_diff` is `tests/mcp_diff.rs`: random streams of request lines through `serve`, every line of the output and of the log against Node's `serve` (`tests/lines/make.mjs`). `mcp_serve` is `tests/mcp_serve.rs`.

## test/mcp.test.js

| Case | Covered by |
| --- | --- |
| SERVER_INFO | `mcp_serve`: an_error_while_a_message_is_handled (the version); `mcp_diff` |
| initialize echoes a known protocol version | `mcp_diff` |
| initialize falls back for an unknown protocol version | `mcp_diff` |
| ping | `mcp_diff` |
| tools/list | `mcp_diff` |
| a notification gets no response | `mcp_diff` |
| an unknown method | `mcp_diff` |
| an invalid request | `mcp_diff` |
| tools/call with bad params | `mcp_diff` |
| tools/call list_targets with no session is not an error | `mcp_diff` |
| the stdio server answers in order and writes only JSON | `mcp_diff` |
| SIGUSR1 does not open the inspector of the stdio server, and it keeps serving | cannot be: Node's inspector; the program crate answers for its signals |
| SIGUSR1 in the first milliseconds never opens the inspector, by the shebang or as the MCP config runs it | cannot be: Node's inspector; the program crate answers for its signals |
| a client response gets no reply | `mcp_diff` |
| an id that is not a string or a finite number is an invalid request | `mcp_diff` |

## test/mcp-extra.test.js

| Case | Covered by |
| --- | --- |
| an error raised while handling a request becomes an internal error response | `mcp_serve`: an_error_while_a_message_is_handled_is_an_internal_error |
| a value that is not an Error is reported as it is | `mcp_serve`: an_error_while_a_message_is_handled_is_an_internal_error |
| serve skips blank lines, answers bad JSON with a parse error and keeps going | `mcp_diff` |
| tools/call arguments must be an object when present | `mcp_diff` |

## test/mcp-stop.test.js

| Case | Covered by |
| --- | --- |
| ksproxy mcp that gets ${signal} during a ${kind} call ends the program, logs the end and exits with ${code} | `mcp_serve`: a_signal_during_a_call |
| a signal while no call runs ends ksproxy mcp with its code, with the input still open | `mcp_serve`: a_signal_while_no_call_runs |
| a second signal does not wait for the call to end, and the code is that of the first | `mcp_serve`: a_second_signal |
| serve takes the signals of its process when it is given none, and leaves no listener | `mcp_serve`: a_signal_of_the_process_stops_the_server |
| a client whose output fails ends the program of the running call, and no waiting call starts | `mcp_serve`: a_client_that_is_gone_at_an_answer; a_client_whose_input_fails (the running program) |
| a client whose input fails ends the program of the running call | `mcp_serve`: a_client_whose_input_fails |
| a real ksproxy mcp whose client is gone at an answer starts no further call and ends with 0 | `mcp_serve`: a_client_that_is_gone_at_an_answer |
| at the end of the input every call that was read is answered, and the exit code is 0 | `mcp_serve`: at_the_end_of_the_input_every_call_is_answered |
| a signal ends the wait for the reviewer of ksproxy start | `mcp_serve`: a_signal_ends_the_wait_for_the_reviewer |
| a ${kind} call whose session ${how} ends within about 2 seconds, and the agent is told | `tools_calls`: a_program_ends_with_its_session, a_session_file_of_another_session |
| a call of ksproxy mcp --all-projects ends with its session too | `mcp_all` |
| a session file that is written again for the same session ends no call | `tools_calls`: a_session_file_written_again_or_one_that_cannot_be_read_ends_no_call |
| a session file that ${how} ends no call while the start of the session runs | `tools_calls`: a_session_file_written_again_or_one_that_cannot_be_read_ends_no_call |
| a call ends when the process of its session is killed and the session file ${how} | `tools_calls`: a_call_ends_when_the_process_of_its_session_is_gone |
| at the end of the input serve ends only once the output has taken every answer | `mcp_serve`: at_the_end_of_the_input_every_call_is_answered |
| a call that is not one of ksproxy mcp, as one of the network listener, goes on when the session ends | `tools_calls`: a_session_file_written_again_... (not-stdio) |
| the look at the session never keeps the process alive and is gone after the call | cannot be: the look is part of the call's future and ends with it |

## test/mcp-direct.test.js: the tool list and the poll (src/mcp.js)

| Case | Covered by |
| --- | --- |
| the tools of the live session come after the fixed tools and go with it | `mcp_diff` (tools/list), `tools_answers` |
| without an mcp target in the inventory, tools/list never reads the session | `mcp_diff` (the inventories) |
| a name that a fixed tool has, or that comes twice, is neither listed nor routed; an unknown name | `tools_calls`: a_tool_of_the_session_is_routed, `mcp_diff` |
| the poll: a notification only when the list really changed, only once a list was given | `mcp_serve`: a_notification_only_when_the_list_really_changed |
| ksproxy mcp declares listChanged and notifies only with an mcp target | `mcp_serve`: the_server_announces_a_changed_list, `mcp_diff` (initialize) |
| a session through start, each project | the part start and `ksproxy`: they need the whole program |


## Every project (src/all-projects.js)

`all_projects` is `tests/all_projects.rs`. `mcp_diff (all)` is the second half of `tests/mcp_diff.rs`: random streams of request lines through `serve_all` with three projects, against Node's `serveAll`.

## test/all-projects-names.test.js

| Case | Covered by |
| --- | --- |
| parseName takes PROJECT/TARGET, and default is the default project | `all_projects`: parse_name_and_full_name_answer_as_node |
| parseName takes the longest names of both rules, and nothing longer | `all_projects`: parse_name_and_full_name_answer_as_node |
| parseName gives null for anything that is not PROJECT/TARGET by both name rules | `all_projects`: parse_name_and_full_name_answer_as_node |
| parseName makes no long list of a long text with many slashes | `all_projects`: parse_name_and_full_name_answer_as_node |
| fullName writes the name that parseName reads | `all_projects`: parse_name_and_full_name_answer_as_node |
| directName gives PROJECT__TARGET__TOOL, with default for the default project | `all_projects`: direct_name_answers_as_node |
| directName gives a name of 50 characters as it is, and shortens a longer one to at most 50 | `all_projects`: direct_name_answers_as_node |
| directName always shortens the name of a project that holds __, so it never reads as the name of another project | `all_projects`: direct_name_answers_as_node |
| directName: a shortened name never holds __ and a plain one always does, so the two are never equal | `all_projects`: direct_name_answers_as_node |
| directName never gives the name of a fixed tool | no fixed tool holds __ or ends in _ and 8 hex digits: `all_projects`: each_tool_of_an_mcp_server |
| directName gives the same name each time, and another one for another project, target or tool | `all_projects`: direct_name_answers_as_node |

## test/all-projects.test.js

| Case | Covered by |
| --- | --- |
| initialize, tools/list and tools/call of handleMessage ask the backend it is given, and no other | `mcp_serve`: an_error_while_a_message_is_handled; `mcp_diff` |
| oneProject, the backend when none is given, answers as the functions of one project | `mcp_serve`: an_error_while_a_message_is_handled; `mcp_diff` |
| inventoryForTools and mayHaveMcp say whether a project may have tools of a live session | `mcp_diff` (all); `all_projects`: the_tool_list_names_the_targets |
| the instructions name a target PROJECT/TARGET and say how every project is started | `mcp_diff` (all); `all_projects`: the_tool_list_names_the_targets |
| a target that is not a text, or is not PROJECT/TARGET, reaches no project and no log, with the tool of every kind | `mcp_diff` (all) |
| a project that is not running gets its own text, whether it exists or not, and no other project gets the call | `mcp_diff` (all) |
| a project folder that is a link is never followed: not by a call, the list, or the tools of its MCP servers | `all_projects`: a_project_folder_that_is_a_link_is_never_followed |
| a target with the same name in three projects: the call reaches the one that is named, by its rules, and is in its log only | `mcp_diff` (all) |
| projectOfCall gives the project before the call runs, and the session is read when it runs | `all_projects`: a_call_reads_the_session_when_it_runs |
| the options of a call are passed on: the origin, the signal, the reviewer and stderr | `mcp_all_serve`, `tools_calls` |
| an unknown target is answered with full names, and logged with the short ones | `mcp_diff` (all) |
| only the exact start of a refusal of this call gets the full name, and nothing after it changes | `mcp_diff` (all) |
| the output of a program that starts with REFUSED is not changed | `mcp_diff` (all) |
| list_targets gives the targets of every running project, the default first, then by name, with one entry in each log | `mcp_diff` (all) |
| list_targets with a project gives that project only, and takes nothing but the name of one | `mcp_diff` (all) |
| list_targets never rejects: a session that cannot be shown gives the internal error of today | `all_projects`: list_targets_never_fails |
| the tool list has the tool of every kind that some inventory names, as copies that name a target PROJECT/TARGET | `all_projects`: the_tool_list_names_the_targets; `mcp_diff` (all) |
| a projects folder that cannot be read may name every kind, and the running projects keep the tools of their MCP servers | `all_projects`: the_tool_list_names_the_targets; `mcp_diff` (all) |
| the tools of MCP servers: the same target and tool in three projects have three names, and each call reaches its own | `all_projects`: each_tool_of_an_mcp_server |
| a tool name of neither form that the tools of MCP servers have is answered without reading anything | `all_projects`: each_tool_of_an_mcp_server |
| a refusal of a tool of an MCP server shows the full name of its target | `all_projects`: each_tool_of_an_mcp_server |
| a tool of a project that stops between the list and the call, or between the routing and the run, is an unknown tool | `all_projects`: each_tool_of_an_mcp_server |
| a long name, and a project whose name holds __, give a shortened name that calls the same tool | `all_projects`: a_long_name_and_a_project_with_two_underscores_give_shortened_names_that_call_the_same_tool |
| two tools that get one shortened name are both left out, and the name calls neither | `all_projects`: two_tools_with_one_shortened_name_are_both_left_out_and_the_name_calls_neither |
| the stamp of the tool list changes with every inventory, project folder and session, and only with them | `all_projects`: the_stamp_changes |
| the stamp changes when the process of a project ends without a word | `all_projects`: the_stamp_changes |
| a file or a folder that cannot be looked at does not hide what changes in another project | `all_projects`: the_stamp_changes |
| the watch of the tool list for every project: a notification when it changed, and no ps and no inventory while nothing does | `mcp_serve`: a_notification_only_when_the_list_really_changed; `all_projects`: the_stamp_changes |
| projects and targets named as the members of every object are only names | `mcp_diff` (all) |
| the description of a tool of an MCP server always starts with where it comes from | `all_projects`: each_tool_of_an_mcp_server |

## test/all-projects-kinds.test.js

| Case | Covered by |
| --- | --- |
| every kind: a call reaches only the project that its target names, by the rules of that project, and is in its log only | `mcp_diff` (all) with the test kinds; each real kind: its part |
| the list and the tools of the MCP servers of the same starts, through handleMessage | `mcp_diff` (all); a real start: the part start |
| a project that stops takes its targets and tools with it, and the others go on | `mcp_diff` (all); a real start: the part start |

## test/mcp-all.test.js

| Case | Covered by |
| --- | --- |
| a call that has not ended delays neither a call of another project, nor ping, tools/list and list_targets | `mcp_all_serve`: a_call_delays_no_other_project |
| the calls of one project run one after the other, and are answered in the order they came | `mcp_all_serve`: a_call_delays_no_other_project |
| one list_targets runs at a time: another one waits for it, and nothing else does | `mcp_all_serve` (one queue for them), `mcp_diff` (all); a real start: the part start |
| a stop drops each list_targets that waits, and waits for the one that runs | `mcp_all_serve`: a_signal_ends_the_programs |
| many list_targets at once do not make a real start refuse a call | `mcp_all_serve` (one queue for them), `mcp_diff` (all); a real start: the part start |
| a waiting call that is cancelled never starts and gets no answer; nothing else is cancelled | `mcp_all_serve`: a_cancel_drops_a_call_that_waits; `mcp_diff` (all) |
| a cancel reaches only the calls that came before it | `mcp_all_serve`: a_cancel_drops_a_call_that_waits; `mcp_diff` (all) |
| the end of the input: the running call and the waiting one are answered, then it ends with 0 | `mcp_all_serve`: a_call_delays_no_other_project; `mcp_diff` (all) |
| at the end of the input it ends only when the output has taken every answer | `mcp_all_serve`: a_call_delays_no_other_project; `mcp_diff` (all) |
| the output fails, so the client is gone: the programs are stopped, the waiting calls dropped, and it ends with 0 | `mcp_all_serve`: an_answer_that_cannot_be_written |
| an input that fails is a client that is gone too | `mcp_all_serve`: an_answer_that_cannot_be_written |
| an answer that cannot be written is the last write, and stops the calls of every project | `mcp_all_serve`: an_answer_that_cannot_be_written |
| a call that waits behind an answer that cannot be written never starts | `mcp_all_serve`: an_answer_that_cannot_be_written |
| the same when the output still holds data that the client never read, and the client goes just before the answer | `mcp_all_serve`: an_answer_that_cannot_be_written |
| an answer that cannot be written ends a server that has nothing else to do | `mcp_all_serve`: an_answer_that_cannot_be_written |
| ${name}: the programs of two projects are stopped, their ends are in the logs, and it ends with ${code} | `mcp_all_serve`: a_signal_ends_the_programs |
| after a stop nothing new starts: a line of a piece of input that was read before it is not looked at | `mcp_all_serve`: a_signal_ends_the_programs |
| a signal while nothing runs, and after the end of the input, ends it with the code of the signal | `mcp_all_serve`: a_call_delays_no_other_project; `mcp_diff` (all) |
| a first signal after the client is gone still waits for the log, and gives its code; only a second one does not wait | the stop switch: `mcp_serve`: a_signal_while_no_call_runs, a_second_signal |
| a stop waits neither for a call that start carries out nor for the reviewer | `mcp_serve`: a_signal_ends_the_wait_for_the_reviewer; a call of start: the part wire |
| a call that start carries out goes on there when the server stops: its program ends as it would have, or at its time limit, and start writes its end | `mcp_serve`: a_signal_ends_the_wait_for_the_reviewer; a call of start: the part wire |
| what is no request is answered as today: no JSON, a wrong shape, wrong parameters, a blank line and a notification | `mcp_diff` (all) |
| a project that the environment names chooses nothing, and the process is the default for the signals | `mcp_diff` (all) |
| the client is told when a project is made, started or stopped, and a check costs no ps and no inventory | `mcp_serve`: the_server_announces_a_changed_list; `all_projects`: the_stamp_changes |
| a real process serves two projects, and ends with 0 at the end of its input | the program crate: it needs the whole program |
| a real process that gets SIGTERM, or whose client is gone, leaves no program behind and ends, with its input still open | the program crate: it needs the whole program |
| a real process whose client closes both pipes does not start the call that waits behind the running one | the program crate: it needs the whole program |
| a real process gives a client that reads late every byte of its answers, and ends at a signal when nobody reads them | the program crate: it needs the whole program |


## Lines without a test

Line coverage is measured as `INTERFACES.md` says, read per line from `llvm-cov export -format=lcov`.

| Line | Why |
| --- | --- |
| `all_projects.rs`, a tool of a session without a name; a listed target that is no object | cannot be: `read_session_tools` gives every tool a name, and the list builds objects |
| `mcp_all.rs`, a queue whose next call has no turn | cannot be: every waiting call has one |
| `stdio.rs`, the end of the stream of a signal | cannot be: it never ends |
| `tools/brokered.rs`, no kind for a key that was just found | cannot be |
| `tools/call.rs`, the end of the arm that only kills the program | cannot be: it never gives a value |

## Found in review

| Case | Covered by |
| --- | --- |
| a brokered call: `perform` gets the record (`open.target`), not the inventory target of `opened`; so do the rules, the reviewer, the limits and the hidden forms | `tools_broker`: perform_gets_the_record_and_not_the_inventory_target; `tools_diff`, whose two targets differ |
| a call is counted as running before the cut of a reconnect is looked at | `tools_broker`: a_call_is_counted_before_the_look_at_the_cut, a_call_is_counted_as_running_from_before_it_looks_for_a_reconnect |
| a client that goes during a call with an answer unread ends the server and the call | `mcp_serve`: a_client_that_goes_during_a_call_with_an_answer_unread |
| a panic in any method of `Kind` that a call, `list_targets` or `tools/list` reaches ends no server; each call is answered and has its log line; its text written nowhere, and later panics are still shown | `panics`; a new method of the trait fails every_method_of_a_kind_has_its_place_in_this_test |
| a panic while the inventory is loaded for a tool list (the kinds are asked about every target) is an inventory that cannot be read, in both servers, at `initialize`, `tools/list` and a tool that is not a fixed one | `panics`: the places of validate, tunnel_problem, tunnel_way and secrets |
| a panic of `perform` after it has waited is a failed call, and its text is written nowhere | `panics` |
| a character cut at the end of the input is dropped, as by Node | `mcp_serve`: a_character_cut_at_the_end_of_the_input_is_dropped |
| one callId for the start and the refusal of a call | `tools_calls`: a_program_ends_with_its_session; `tools_broker`: a_perform_that_fails_or_panics |
| a stopped or cut-off program did not end on its own: a cut folder is dropped, from both parts | `tools_calls`: a_program_that_was_stopped, a_program_whose_output_was_cut_off |
| a program of `ksproxy mcp` ends with its session; an unreadable session file ends none | `mcp_serve`: a_program_of_ksproxy_mcp_ends_with_its_session; `tools_calls`: a_session_file_written_again |
| no acknowledgement is waited for unless the session says so | `tools_calls`: a_call_that_start_never_runs |
| lines that waited behind an answer that cannot be written start nothing | `mcp_serve`: a_write_that_fails_with_lines_waiting |
| a tool of the session with the name of a fixed tool, or one name twice | `tools_calls`: a_tool_of_the_session_with_a_taken_name |
| perform hears its time limit and has a grace; the tunnel gate is held while it runs; a plain user name is shown | `tools_broker`: perform_hears_the_time_limit, the_gate_of_the_tunnel, a_plain_user_name |
| a client that reads late holds up no call, in both servers | `mcp_serve`, `mcp_all_serve`: a_client_that_reads_late_holds_up_no_call |
| a client that is gone and shows it only a moment after a write starts no further call, also when an answer pushed just before is not yet taken | `mcp_serve`: a_client_that_is_gone_shows_late_and_still_starts_no_call; `mcp_all_serve`: a_client_that_is_gone_shows_late_and_still_starts_no_further_call |
| the first look at the tool list comes one poll after the start of the watch, in both servers | `mcp_serve`: a_change_before_the_first_look_is_announced; `mcp_all_serve`: the_first_look_of_every_project_comes_one_poll_after_the_start |
| a client that sends more often than the poll still gets its notification, in both servers | `mcp_serve`, `mcp_all_serve`: messages_do_not_put_off_the_look_at_the_list |
| a panic in the call of one project ends no server | `mcp_all_serve`: a_panic_in_the_call_of_one_project |
| every project: a linked folder gives no tools | `all_projects`: a_linked_project_folder |
| every project: the call leaves at a stop, ends with its session, a second signal does not wait, a client that is gone starts no waiting call | `mcp_all_serve`: a_signal_ends_the_wait_for_the_reviewer, a_program_of_a_project_ends_with_its_session, a_second_signal, a_call_that_waits_behind_an_answer |
| the scrub folds the case of folder names on darwin only, as Node | `tools_diff`: both recordings of `diff/make.mjs`, one with `process.platform` as darwin; each is played with that platform on every machine |
| a folder under a long `TMPDIR` or a linked `/tmp` (a Mac) | the folders of the tests are under `/tmp`; `./mac-tmp.sh cargo test -p ksp-agent` passes |
