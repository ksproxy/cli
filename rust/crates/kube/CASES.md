# The cases of the JavaScript tests of the part kube

- `replay` is `tests/replay.rs`: every call that the JavaScript tests make to the kind, with the files that were there, against what Node answered (`tests/cases/record.sh`). The number is how many different calls.
- `answers` is `tests/answers.rs`: the recorded answers of `rust/answers/`, which hold the calls of these tests to the functions of `cluster.js`, `index.js` and `routes.js`.
- `cluster` is `tests/cluster.rs`, with a stand-in kubectl (`tests/common/fake-kubectl.sh`); `cases` is `tests/cases.rs`.
- `forward` is `tests/forward.rs`, with a stand-in kubectl that serves a fake API server (`tests/common/api.rs`).
- `routes` is `tests/routes.rs`, `contract` is `tests/contract.rs`, `random` is `tests/random.rs` (random calls against Node; `KSPROXY_RANDOM` names a folder with more of them). `tests/random/calls.jsonl.gz` is made by `node tests/random/make-calls.mjs tests/random/calls.jsonl.gz`, from Node 0.28.0 with the seed `0.28.0-12` and the count 15000.
- What a case asserts beyond the part (the program that then runs, the text of a tool answer, the log, the screen) is covered by the part that does it.

test/kind-contract.js: `contract`.

## test/kube.test.js

| Case | Covered by |
| --- | --- |
| REJECT_PATHS is the exact spec string | `cases`: `the_reject_paths_of_a_proxy_that_opens_none_are_the_exact_text` |
| hardRefusal returns null for ordinary read commands | `answers` |
| hardRefusal returns null for manifests inside a root | `answers` |
| hardRefusal v3 narrows the manifest surface to single regular files | `answers` |
| hardRefusal refuses what the spec forbids | `answers` |
| hardRefusal v2 refuses every row of the allowlist table | `answers` |
| hardRefusal v2 allows the listed commands | `answers` |
| hardRefusal treats a filesystem-root manifest root as containing everything | `answers` |
| kubeconfigText has the exact credential-free shape | `answers` |
| kubeconfigText with two targets has a single none user | `answers` |
| proxyArgs and kubectlArgs | `answers` |
| portListening | `cluster`: `a_missing_kubeconfig_and_a_port_in_use_fail_before_anything_runs` |
| openCluster and closeCluster with the stub | `cluster`: `a_cluster_opens_with_its_proxy_and_closes` |
| openCluster reports auth when the proxy answers 401 | `cluster`: `an_answer_401_is_auth_and_500_is_fail` |
| openCluster reports fail for a 500 answer | `cluster`: `an_answer_401_is_auth_and_500_is_fail` |
| openCluster fails for a missing kubeconfig | `cluster`: `a_missing_kubeconfig_and_a_port_in_use_fail_before_anything_runs` |
| openCluster fails when the port is already in use | `cluster`: `a_missing_kubeconfig_and_a_port_in_use_fail_before_anything_runs` |
| openCluster opens and closes a tunnel first | `cluster`: `the_tunnel_is_opened_first_and_closed_after_the_proxy` |
| closeCluster stops the tunnel by the pid that open kept when the exit hangs | `cluster`: `the_tunnel_is_opened_first_and_closed_after_the_proxy`; how the pid ends the ssh is of the part ssh |
| openCluster reports a tunnel failure | `cluster`: `a_tunnel_that_does_not_open_is_said_with_the_secret_it_got` |
| hardRefusalDetail gives a short reason for every refusal row | `answers` |
| hardRefusal keeps its exact long reasons | `answers` |

## test/kube-block.test.js

| Case | Covered by |
| --- | --- |
| block is a key of the kind: a missing list and [] give [], a list is copied, anything else is an error | `cases`: `block_is_a_key_of_the_kind` |
| block wins over a matching rule, a rule that names a closed word, "any" and review; the refusal is fixed and never reviewed | `replay`, 13 |
| block is tried after the shape of the arguments and before the gate and the rules | `replay`, 12 |
| only narrower (a): no block, a missing block and [] decide the same, for every command of the table | `replay`, 320 |
| only narrower (b): with block, a command is refused with the block text, or decided exactly as without the field | `replay`, 756 |
| block opens nothing: a command that no rule allows is not allowed by a block rule, and the first matching rule is named | `replay`, 3 |
| a slow regex block rule counts as matching, with the text that says why; a long command is blocked by a regex rule | `replay`, 4 |
| what a block rule sees: every word, flags and the container command after -- included, in the order written | `replay`, 12 |
| forms a block rule does not see: another spelling of the resource, another place of a flag, a path of --raw | `replay`, 37 |
| forms that neither block nor allow sees: an empty word, a word with a space, letter case, a star and a flag | `replay`, 13 |
| a block rule needs no ending and takes no flag: a rule with a plus sign is an ordinary word rule | `cases`: `block_is_a_key_of_the_kind` |
| the warnings: a slow block rule first, then the dead allow rules; none when unsure; none without block | `replay`, 11 |
| a dead allow rule gives no warning about the proxy lock, and does not hide the warning of a live rule | `replay`, 5 |
| the second lock: a dead allow rule opens no path of the proxy; a rule that a block rule only narrows still does | `replay`, 1; `answers` |
| the proxy of a cluster is started with the lock that its block list leaves | `cluster`: `the_proxy_starts_with_the_paths_that_the_rules_do_not_open` |
| the agent notes: one line after the allowed line for a target with a block list, none without | `cases`: `the_notes_have_one_line_for_a_block_list_after_the_allowed_line` |
| the record carries block only when it is not empty, so the session and list_targets of a target without it are unchanged | `replay`, 3 |
| the check of a call (forCheck) and the fields of a decision: the block list stays on the target | `replay`, 5 |
| a block rule that can only match a call the gate refuses gets a warning: kubectl first, a capital verb, a flag first, a control character | `replay`, 30 |
| a block rule that can block a call stays silent, also when it looks like a mistake | `replay`, 36 |
| no warned block rule blocks a call that the gate allows, unless a rule of allow writes its first word | `replay`, 178 |
| a slow block rule does not make an allow rule with the same number dead: the path of the rule stays open | `replay`, 4; `answers` |

## test/kube-extra.test.js

| Case | Covered by |
| --- | --- |
| a manifest whose file type cannot be read is refused as not a single file | `answers`; a file type that cannot be read cannot be made without a stand-in for `stat`, which the Rust gate does not take: the refusal for what is no file is in `replay` |
| portListening: a connection that met itself, as loopback can do at a port of the ephemeral range, is no answer | `src/cluster.rs`: `a_connection_that_met_itself_is_no_answer`, `a_look_that_met_itself_finds_nothing_listening` (Linux) |
| portListening gives up when the connection stays silent past the timeout | the limit is `tokio::time::timeout` around the connect (`port_listening`); a connect to this machine that stays silent cannot be made |
| probeVersion answers fail when the server never replies | `cluster`: `a_proxy_that_never_answers_probes_as_fail_and_a_closed_port_too` |
| closeCluster accepts a missing handle and does nothing | no case in Rust: there is no missing handle; a second close does nothing, `cluster`: `the_tunnel_is_opened_first_and_closed_after_the_proxy` |
| closeCluster sends SIGKILL to a proxy that ignores SIGTERM | `cluster`: `a_proxy_that_ignores_sigterm_gets_sigkill` |
| closeCluster signals a proxy that stays up past the grace period with SIGTERM first, then SIGKILL | `cluster`: `a_proxy_that_ignores_sigterm_gets_sigkill`, `a_proxy_of_the_screen_that_stays_gets_sigkill_with_its_group_and_one_of_start_alone` |
| closeCluster does not signal a proxy that already exited | `src/process.rs`: `nothing_is_signalled_once_the_exit_was_seen` |
| closeCluster never throws, whatever fails while closing | no case in Rust: `close` returns nothing and passes over each failure |
| closeCluster removes the pid file | `cluster`: `a_cluster_opens_with_its_proxy_and_closes` |
| openCluster reports a kubectl that cannot be started | `cluster`: `a_kubectl_that_cannot_be_started_and_a_log_that_cannot_be_made_are_said` |
| openCluster reports the system error when its log file cannot be created | `cluster`: `a_kubectl_that_cannot_be_started_and_a_log_that_cannot_be_made_are_said` |
| reapStaleProxies leaves a proxy alone when it cannot be signalled, and still removes the record | `cluster`: `a_proxy_that_cannot_be_signalled_stays_and_its_record_goes` |
| reapStaleProxies escalates to SIGKILL when SIGTERM does not end the proxy in time, both to the proxy alone | `cluster`: `a_stale_proxy_gets_sigterm_and_then_sigkill_alone_or_with_its_group` |
| reapStaleProxies: a proxy in a group, whose record says group, gets SIGTERM alone and the SIGKILL with its group | `cluster`: `a_stale_proxy_gets_sigterm_and_then_sigkill_alone_or_with_its_group` |
| reapStaleProxies survives a failing SIGKILL | `cluster`: `a_sigkill_that_fails_is_passed_over` |
| reapStaleProxies stops a proxy whose command line is only the recorded program name | `cluster`: `a_program_that_hides_its_arguments_is_stopped_when_its_name_is_the_recorded_one` |
| reapStaleProxies leaves a process with hidden arguments alone without a recorded name, or with another name | `cluster`: `only_the_same_process_that_is_a_proxy_is_signalled` |
| reapStaleProxies tolerates a record it cannot read or remove | `cluster`: `only_the_same_process_that_is_a_proxy_is_signalled` |

## test/kube-from-file.test.js

| Case | Covered by |
| --- | --- |
| the gate accepts create configmap with --from-file in every form kubectl reads | `answers`; `cases`: `the_gate_accepts_a_from_file_in_every_form_that_kubectl_reads` |
| the gate refuses a --from-file without a path, outside create configmap, or in another form | `cases`: `the_gate_refuses_a_from_file_without_a_path_outside_create_configmap_or_in_another_form` |
| manifestRoots never opens --from-file, and fileRoots never opens -f, --filename or --patch-file | `answers` |
| --from-env-file, --template, -k and secrets keep their refusals, with fileRoots and with allow any | `replay`, 6 |
| decideKube gives the gate the fileRoots, the protected list and the problem of the target, and its rules come after | `replay`, 9 |
| open keeps whether the protected files were unknown, and record adds the three fields only for a target with fileRoots | `replay`; `cluster`: `the_kind_opens_a_target_checks_it_and_closes_it` |
| forCheck gives the target as a session records it, and never refuses | `replay`, 4 |
| the agent text says what --from-file takes, or that it is refused | `cases`: `the_notes_say_what_from_file_takes_or_that_it_is_refused` |
| a session runs create configmap with a file and a folder inside fileRoots, unchanged, and refuses one outside without running | `replay`; the run of `ksproxy start` around it is of the part start |
| ksproxy check --kube decides --from-file as a session does, with and without a tunnel | `replay`, 21 |
| a comma or a double quote in a --from-file value is refused before its form, and a relative path or a ".." part after it | `cases`: `a_comma_or_a_quote_is_refused_before_the_form_and_a_relative_path_after_it` |
| the two inputs of the review are refused at the gate and by ksproxy check, with allow any | `replay`, 9 |
| ksproxy check kube allows a file under a root named .kube inside another root, in both orders of the roots | `replay`, 9 |

## test/kube-group.test.js

| Case | Covered by |
| --- | --- |
| a Ctrl-C to the group of the screen leaves the proxy of a start in it alive, and the stop of that start ends it | `cluster`: `a_proxy_of_the_screen_leads_its_own_session_and_sigterm_spares_what_it_started`; the run of `ksproxy start` around it is of the part start |
| a start in the screen that fails half way, with its cluster up, ends the proxy | `cluster`: `dropping_the_handle_or_the_open_ends_the_proxy_and_the_tunnel`; the run of `ksproxy start` around it is of the part start |
| a proxy that a killed screen left is found by its pid file and stopped by the next start, as before | `replay`; `cluster`: `the_kind_says_how_many_proxies_of_an_earlier_run_it_closed` |
| closeCluster of a proxy of the screen: SIGTERM to the proxy alone, so that a browser it opened lives on | `cluster`: `a_proxy_of_the_screen_leads_its_own_session_and_sigterm_spares_what_it_started` |
| closeCluster of a proxy of the screen that stays up after SIGTERM: the SIGKILL goes to its whole group | `cluster`: `a_proxy_of_the_screen_that_stays_gets_sigkill_with_its_group_and_one_of_start_alone` |
| closeCluster of a proxy of ksproxy start: SIGTERM and SIGKILL go to the proxy alone, as before | `cluster`: `a_proxy_of_the_screen_that_stays_gets_sigkill_with_its_group_and_one_of_start_alone` |
| the close limit of a cluster kills the proxy of the screen with its group, and that of ksproxy start alone | `cluster`: `the_close_limit_kills_the_proxy_at_once` |
| reapStaleProxies: a stale proxy of the screen that stays up after SIGTERM gets the SIGKILL with its whole group | `cluster`: `a_stale_proxy_gets_sigterm_and_then_sigkill_alone_or_with_its_group` |
| a Ctrl-C at the terminal while the proxy starts ends it at once, with the lines of before: SKIPPED, it did not start | the Ctrl-C reaches the proxy in the group of ksproxy (`a_cluster_opens_with_its_proxy_and_closes`); the run of `ksproxy start` around it is of the part start |
| a Ctrl-C at the terminal while the proxy is probed ends it at once, with the lines of before | as above; the run of `ksproxy start` around it is of the part start |
| ksproxy start runs its proxy in its own process group, which holds the terminal, as before; its pid file names no group | `cluster`: `a_cluster_opens_with_its_proxy_and_closes` |
| a SIGTERM to ksproxy start alone while the proxy is probed reaches the proxy only at the close, as before | the run of `ksproxy start` around it is of the part start |
| a stop of a start in the screen while the proxy starts ends it at once: a SIGINT to its group, it did not start | `cluster`: `a_stop_of_the_screen_while_the_proxy_starts_sends_sigint_to_its_group_at_once` |
| a stop of a start in the screen while the proxy is probed ends it at once | `cluster`: `a_stop_of_the_screen_while_the_proxy_starts_sends_sigint_to_its_group_at_once` (the same watch holds through the probe) |

## test/kube-named.test.js

| Case | Covered by |
| --- | --- |
| exec web1 -- ls -la /app is allowed only by a rule that names exec | `replay`, 8 |
| a rule that names the verb exec lets its command words through, also a secret-looking one | `replay`, 9 |
| get secrets is allowed by a rule that writes secrets, and by nothing else | `replay`, 9 |
| a flag outside the list is allowed where the rule writes it | `replay`, 5 |
| config and the flags that pick another cluster stay refused under every rule, also one that writes them | `replay`, 17 |
| cp: a path on this machine must be written in the rule | `replay`, 8 |
| "--" must be named and after a word that is not a flag, and only the first one counts | `replay`, 10 |
| create token, cluster-info dump, the word after auth and edit-last-applied open when every word is named | `replay`, 27 |
| a combined short flag, the value of -o and --from-file outside create configmap open when named | `replay`, 14 |
| the path checks of the fields stay, named or not, and say which field is missing | `replay`, 8 |
| never wider: every built-in refusal of today stays refused under a wildcard, an unwritten regex and any | `replay`, 633 |
| the gate with nothing named decides as on the base commit | `answers` |
| a refusal of an unknown verb is not sent to the reviewer, and a review never opens a closed thing | `replay`, 3 |
| ruleWarnings adds a warning for a rule that a missing field stops | `replay`, 3 |
| the reject list of kubectl proxy drops a path only for what a rule names | `answers` |
| the proxy of a cluster rejects the paths its own rules do not open, at the open and at a reconnect | `cluster`: `the_proxy_starts_with_the_paths_that_the_rules_do_not_open`; a reconnect calls `open` again (part start) |
| a rule that writes a guarded word but does not open its path gets one warning, and a rule that works none | `replay`, 14 |
| a word that touches an open part of a pattern is not written: the gate refuses, and the rule gets a warning | `replay`, 32; `answers` |
| a regex rule with "=" or an escaped character in a piece writes the whole command for kustomize | `replay`, 5; `answers` |
| two alternatives that each write one of two words do not open what both open | `replay`, 6 |
| kustomize takes only words that the rule writes | `replay`, 43; `answers` |
| "-n x get" can never allow anything and gets a warning | `replay`, 1 |
| a verb outside the list takes only the flags the rule names, and -n | `replay`, 11 |
| a verb outside the list takes a path of this machine or an address only where the rule writes it | `replay`, 15 |
| --server, -s and --proxy-url choose where the call goes, in every form, under every rule | `replay`, 28 |
| after "--" the secret test is skipped only for exec, run and debug | `replay`, 6 |
| a word rule that can never allow anything gets a warning, and a rule that works none | `replay`, 4 |
| the agent text names what no rule opens | `answers` |
| a plain word that a group follows or comes before is read by the lock, as the gate names it | `replay`, 18 |
| the lock opens nothing that the gate cannot name, and reads the resource as a whole word | `replay`, 1 |
| the "holds" warning: only where no command can name the word, and only at the verb or a resource place | `replay`, 13 |
| the plain pieces of the lock hold ":" and "@" | `replay`, 2 |
| the lock opens nothing for a pattern that names nothing, or for a first word that never comes first | `replay`, 4 |
| the "holds" warning reads a word only where it stands apart from plain characters | `replay`, 15 |
| the lock drops a word that a space that may be missing, or a \s, follows, as the gate does not name it there | `replay`, 10 |
| the "holds" warning asks the whole pattern, and an empty alternative holds nothing | `replay`, 2 |
| a pattern in which the gate names nothing gets no "holds" warning, whose advice would not help | `replay`, 7; `answers` |
| the lock reads no word that the count of the naming cannot reach in the whole pattern | `replay`, 2 |
| when the count of namedInPattern runs out, the lock stays shut and the rule is told | `replay`, 7 |
| the lock stops at a piece with ":" or "@" only when it is not plain text | `replay`, 4 |
| the lock keeps a word only where its own part of the pattern can name it | `replay`, 2 |
| a group with a count of once is a piece of the pattern, whose words the "holds" warning reads | `replay`, 2 |
| kustomize without a folder: an alternative is whole only with plain spaces and plain pieces | `replay`, 3 |
| a class inside a group does not end the group for the lock | `replay`, 1 |
| the secrets path opens only for a verb that reads a resource type, never for a pod name or a container command | `replay`, 2 |
| the lock opens nothing for a rule under which the gate refuses every command of the path | `replay`, 14 |
| a lock warning only where no rule of the target opens the path, with a text that is true for a rule that works | `replay`, 4 |
| the "holds" warning reads a space written as \x20, \u0020, [ ] or "\ " | `replay`, 8 |
| a refusal proves the lock shut only when it falls on words the pattern writes, not on a character it chose | `replay`, 7 |
| the words of a container command are dropped in their own part of the pattern only | `replay`, 6 |
| a sample that the naming could not read for its count or time proves nothing | `replay`, 3 |
| the breaks that a sample hides: a space at the start, and the words that ... of a word rule lets stand | `replay`, 2 |

## test/kube-routes.test.js

| Case | Covered by |
| --- | --- |
| a cluster that is open for the port forwards only: its proxy opens its tunnel itself and checks the version; a problem of it is said each time | `routes`: `a_cluster_for_the_port_forwards_only_opens_its_tunnel_and_checks_the_version` |
| open: a cluster that is not open is said each time; then one proxy, its result kept | `routes`: `a_cluster_that_is_not_open_is_said_each_time_then_one_proxy_and_its_result_is_kept` |
| a reconnect of a cluster for the port forwards only asks its problem again, with again, only when its proxy opens again | `routes`: `a_reconnect_asks_the_problem_of_an_own_cluster_again_only_when_its_proxy_opens_again` |
| open: a failure, and a first answer with a problem, are kept until openAgain; the problem closes the proxy | `routes`: `a_failure_and_a_first_problem_are_kept_until_open_again_and_the_problem_closes_the_proxy` |
| open asks each namespace of the cluster once: a route whose namespace has a problem gets it, the others open | `routes`: `open_asks_each_namespace_once_and_a_route_gets_the_problem_of_its_own` |
| a stop while the namespaces are asked closes the new proxy and keeps nothing | `routes`: `a_stop_while_the_namespaces_are_asked_closes_the_new_proxy_and_keeps_nothing` |
| the stop reaches each ask of a namespace, and no namespace after it is asked: at the open and at a reconnect | `routes`: `the_stop_reaches_each_ask_of_a_namespace_and_none_is_asked_after_it` |
| routeMasters gives the route to the open and the openAgain of a cluster | `routes`: `route_masters_send_a_cluster_host_to_the_forwards_and_every_other_to_ssh` |
| asks: only a cluster with a tunnel whose proxy opens it may start an ssh that asks; openMayAsk adds it to routeAsks | `routes`: `only_a_cluster_with_a_tunnel_of_its_own_proxy_may_start_an_ssh_that_asks` |
| socketFor: a cluster that opens its own ssh tunnel has the socket of that tunnel checked too, whose limit is smaller | `routes`: `socket_for_checks_the_socket_of_the_tunnel_of_a_cluster_that_opens_it` |
| connector: the address must be "to"; a stream needs a proxy that is open and well, else the cluster is down | `routes`: `connector_needs_the_address_of_the_route_and_a_proxy_that_is_open_and_well` |
| check and answers: false with no proxy; a check that a reopen overtook keeps what the reopen set | `routes`: `check_is_false_without_a_proxy_and_a_check_that_a_reopen_overtook_keeps_what_the_reopen_set` |
| openAgain: a proxy that answers is kept; one that does not is closed and opened again; a stop or closeAll opens nothing | `routes`: `open_again_keeps_a_proxy_that_answers_else_opens_it_again_and_a_stop_opens_nothing` |
| the stop reaches the start of a proxy: closeAll, or the signal of openAgain, aborts the signal of its open | `routes`: `the_stop_reaches_the_start_of_a_proxy` |
| closeCluster: ends the proxy and says the cluster is down until openAgain; false for a cluster with none | `routes`: `close_cluster_ends_the_proxy_and_the_cluster_is_down_until_open_again` |
| closeAll: waits for an open, closes every proxy, and nothing opens or connects after it | `routes`: `close_all_waits_for_an_open_closes_every_proxy_and_nothing_opens_after_it` |
| routeMasters: a host of a cluster goes to the forwards, every other to the ssh connections; closeAll closes both | `routes`: `route_masters_send_a_cluster_host_to_the_forwards_and_every_other_to_ssh` |
| the text of a cluster that is down, and the places of the routes through one cluster | `routes`: `the_texts_of_a_route_and_its_places` |
| forwardsAgain: the result of a reconnect of a cluster, and a WARN when its forwards did not open again | `routes`: `a_reconnect_whose_forwards_did_not_open_again_is_a_warning` |
| openAgain that keeps a proxy that answers wins over a check that began before it | `routes`: `an_open_again_that_keeps_a_proxy_wins_over_a_check_that_began_before_it` |
| one health answer serves every check of a proxy for ASK_REUSE_MS of the same round, also one still waiting | `routes`: `one_health_answer_serves_every_check_for_the_reuse_time_of_a_round` |

## test/kube-forward.test.js

| Case | Covered by |
| --- | --- |
| forwardAcceptPaths opens only what the streams of the places need, each path once | `answers` (`forward`: `the_accept_paths_the_probe_path_and_the_words_answer_as_node`) |
| openForwardProxy starts kubectl proxy on a socket file, in a group of its own, with no kuberc; close ends it all | `forward`: `the_proxy_starts_on_a_socket_file_in_a_group_of_its_own_with_no_kuberc_and_close_ends_it_all`; `findPod` through it: `the_forwards_of_the_routes_open_the_proxy_a_stream_through_it_and_close_it` |
| openForwardProxy with version: GET /version passes too and is the first answer; an answer that is no version, or a missing kubeconfig, is said without a path | `forward`: `with_the_version_it_is_the_first_answer_and_a_missing_kubeconfig_is_said_without_its_path` |
| openForwardProxy replaces a socket file left by an earlier run, and gives the reason of a bad first answer | `forward`: `a_socket_file_of_an_earlier_run_is_replaced_and_a_bad_first_answer_is_given` |
| openForwardProxy fails, and leaves nothing, when kubectl exits, is missing, or does not listen in time | `forward`: `a_kubectl_that_exits_is_missing_or_does_not_listen_in_time_leaves_nothing` |
| openForwardProxy: a stop while the proxy starts ends the start at once and leaves nothing; one before it starts nothing | `forward`: `a_stop_while_the_proxy_starts_ends_the_start_at_once_and_one_before_it_starts_nothing` |
| openForwardProxy writes the pid file of the proxy before it asks ps for its start time | the file is written before and after `process_start_time` (`Opening::steps`); a `ps` that waits cannot be put in its place. `forward`: `the_proxy_starts_on_a_socket_file_in_a_group_of_its_own_with_no_kuberc_and_close_ends_it_all` |
| with ownTunnel (doctor, whose folder goes) a proxy that did not start is told by the last lines of its log, with nothing to hide | `forward`: `with_the_own_tunnel_a_proxy_that_did_not_start_is_told_by_the_last_lines_of_its_log`; `random` (`logTail` on random logs) |
| closeForwardProxy kills a proxy that ignores SIGTERM within its limit | `forward`: `a_proxy_that_ignores_sigterm_is_killed_within_the_limit_of_the_close` |
| closeForwardProxy signals the proxy alone when its group is gone | `src/process.rs`: `a_signal_to_the_group_of_a_proxy_that_leads_none_reaches_the_proxy` |
| reapStaleProxies stops a proxy of the forwards that a killed run left, by its pid file | `forward`: `a_proxy_of_the_forwards_that_a_killed_run_left_is_stopped_by_its_pid_file_with_its_group` |
| a proxy of the forwards that a killed run left and that stays up after SIGTERM gets the SIGKILL with its whole group | `forward`: `a_proxy_of_the_forwards_that_a_killed_run_left_is_stopped_by_its_pid_file_with_its_group` |
| openForwardProxy gives a failure, and leaves nothing, when a step throws; closeForwardProxy never throws | `forward`: `a_step_that_fails_gives_a_failure_and_leaves_nothing` |
| with its own tunnel, a port of the tunnel that something holds already stops the open before ssh runs, and gets no connection | `forward`: `a_port_of_the_own_tunnel_that_is_held_stops_before_ssh_runs_and_gets_no_connection` |

## test/pod-stream.test.js

| Case | Covered by |
| --- | --- |
| findPod: the first ready pod of the selector by name, and the port that the name of the target port gives | `pod_stream`: `the_first_ready_pod_of_the_selector_by_name_and_the_port_of_the_name`, `the_first_by_name_is_the_first_by_utf16_units`, `random_frames_and_pods_answer_as_node` |
| findPod: a number as target port, none (the port itself), a named pod, and every fixed refusal | `pod_stream`: `a_number_as_target_none_a_named_pod_and_every_fixed_refusal`, `names_are_escaped_in_the_paths_and_the_selector_is_written_as_node_writes_it` |
| apiGet: a proxy that is gone, one that does not answer in time, and an answer that is too large | `pod_stream`: `api_get_a_proxy_that_is_gone_a_slow_one_and_an_answer_too_large` |
| a stream: bytes both ways, 1 byte, 1 MiB, and what was written before it was up; the port of the pod is asked | `pod_stream`: `bytes_both_ways_and_what_was_written_before_it_was_up` |
| the end of what is written does not close the stream: what the far end still sends comes back, then the end | `pod_stream`: `the_end_of_what_is_written_does_not_close_the_stream` |
| the far end closes: the stream ends without an error, and exited has no reason | `pod_stream`: `the_far_end_closes_the_stream_ends_without_an_error_and_writes_are_dropped` |
| failures: a fixed reason on the stream and in exited, never the text of the cluster | `pod_stream`: `failures_a_fixed_reason_never_the_text_of_the_cluster`, `a_read_that_waits_gets_the_failure` |
| a find that fails gives its fixed reason; an upgrade that never comes is too slow | `pod_stream`: `a_connect_that_fails_and_one_that_never_comes` |
| destroyed before it is up: nothing is opened, a write waiting is let go, and exited has no reason | `pod_stream`: `destroyed_before_it_is_up_the_connect_is_given_up_and_a_write_waiting_is_let_go` |
| frameReader: a frame in two pieces, a long length, a message in pieces, and every broken frame | `pod_stream`: `frames_in_pieces_long_lengths_and_a_message_in_pieces`, `every_broken_frame`, `random_frames_and_pods_answer_as_node` |
| clientFrame: masked, with each form of the length; errorReason: two fixed texts | `pod_stream`: `a_client_frame_is_masked_with_each_form_of_the_length`, `the_text_of_the_error_channel_gives_one_of_two_fixed_texts` |
| backpressure: a reader that waits pauses the socket, and nothing is lost | `pod_stream`: `a_reader_that_waits_pauses_the_socket_and_nothing_is_lost`, `a_socket_that_is_not_read_is_not_seen_to_close_and_a_destroy_ends_it` |
| a far end that stops reading: a write waits for room, and is let go when the socket goes | `pod_stream`: `a_far_end_that_stops_reading_a_write_waits_and_is_let_go_when_the_socket_goes` |
| a far end that does not answer the close: the socket is destroyed after the grace time | `pod_stream`: `closed_comes_once_the_connection_is_gone_and_the_stream_was_dropped` |
| apiGet: a body cut off before its end is the proxy that went away; a server that trickles is too slow | `pod_stream`: `api_get_a_body_cut_off_one_that_trickles_no_answer_and_a_stop` |
| a close of the server is answered, and a socket it never ends is destroyed after the grace time | `pod_stream`: `a_close_of_the_server_is_answered_and_a_socket_it_never_ends_is_dropped` |
| an answer 101 whose accept is not the one of the key is refused | `pod_stream`: `failures_a_fixed_reason_never_the_text_of_the_cluster` |
| a stream destroyed while its upgrade ends: the socket that comes is destroyed, nothing is sent | `pod_stream`: `destroyed_before_it_is_up_the_connect_is_given_up_and_a_write_waiting_is_let_go`; Rust drops the connect under way, so no socket can come afterwards |
| frameReader: reserved bits and op codes, a long control frame, a new message inside one in pieces | `pod_stream`: `every_broken_frame`, `frames_in_pieces_long_lengths_and_a_message_in_pieces` |
| pings: only the latest one is answered, and none while more than 64 KiB wait to be sent; at the drain the latest is | `pod_stream`: `pings_only_the_latest_one_is_answered_while_more_than_the_cap_waits` |
| frameReader: a piece of a message over the limit is refused once its head is read, before its body comes | `pod_stream`: `a_message_in_pieces_over_the_limit_is_refused_once_the_head_is_read` |
| frameReader: a frame that comes a byte at a time is held in a few buffers, not one for each byte | no count of buffers in Rust: the bytes of a frame wait in one buffer (`FrameReader`); `pod_stream`: `frames_in_pieces_long_lengths_and_a_message_in_pieces` reads a frame byte by byte |
| frameReader: a message in many small pieces, empty ones too, waits in a few buffers, not one for each piece | no count of pieces in Rust: the pieces of a message wait in one buffer; `pod_stream`: `frames_in_pieces_long_lengths_and_a_message_in_pieces` (20,000 pieces) |
| a socket that closes in the middle of a frame or of a message in pieces: the reason is a broken protocol | `pod_stream`: `a_socket_that_closes_in_the_middle_of_a_frame_or_a_message_broke_the_protocol` |

## test/identity-file.test.js

| Case | Covered by |
| --- | --- |
| checkIdentityFile: left out gives undefined; ~/ is expanded; a path with a space is kept whole | the fields of the ssh connection are checked by ksp-base (`check_identity_file`, `check_ssh_options`, `jumps`); what ssh gets is of the part ssh |
| checkIdentityFile: every refusal with its exact text | the fields of the ssh connection are checked by ksp-base (`check_identity_file`, `check_ssh_options`, `jumps`); what ssh gets is of the part ssh |
| checkSshOptions: left out gives an empty list; a list is kept in its order, a key in any case | the fields of the ssh connection are checked by ksp-base (`check_identity_file`, `check_ssh_options`, `jumps`); what ssh gets is of the part ssh |
| OPTION_SETTINGS is exactly the listed settings: those of a jump but IdentityFile, and WarnWeakCrypto last | the fields of the ssh connection are checked by ksp-base (`check_identity_file`, `check_ssh_options`, `jumps`); what ssh gets is of the part ssh |
| checkSshOptions: WarnWeakCrypto is kept in any letter case and in order, and its value is not checked | the fields of the ssh connection are checked by ksp-base (`check_identity_file`, `check_ssh_options`, `jumps`); what ssh gets is of the part ssh |
| checkSshOptions: WarnWeakCrypto follows the common rules, with their exact text | the fields of the ssh connection are checked by ksp-base (`check_identity_file`, `check_ssh_options`, `jumps`); what ssh gets is of the part ssh |
| checkSshOptions: every refusal with its exact text | the fields of the ssh connection are checked by ksp-base (`check_identity_file`, `check_ssh_options`, `jumps`); what ssh gets is of the part ssh |
| masterArgs: the words of every mix of the two fields, in their order, and none without them | the fields of the ssh connection are checked by ksp-base (`check_identity_file`, `check_ssh_options`, `jumps`); what ssh gets is of the part ssh |
| masterArgs: WarnWeakCrypto comes with the other settings of the owner, after the fixed three and before ServerAliveInterval | the fields of the ssh connection are checked by ksp-base (`check_identity_file`, `check_ssh_options`, `jumps`); what ssh gets is of the part ssh |
| openMaster gives the words to the ssh that opens the connection only, before --, and none without the fields | the fields of the ssh connection are checked by ksp-base (`check_identity_file`, `check_ssh_options`, `jumps`); what ssh gets is of the part ssh |
| openMaster refuses a missing file, a folder and a named pipe before anything runs, and nothing hangs | the fields of the ssh connection are checked by ksp-base (`check_identity_file`, `check_ssh_options`, `jumps`); what ssh gets is of the part ssh |
| openMaster never reads the file: a file with mode 0000 passes the check | the fields of the ssh connection are checked by ksp-base (`check_identity_file`, `check_ssh_options`, `jumps`); what ssh gets is of the part ssh |
| the ssh kind accepts and keeps both fields, keeps them out of its record, and still refuses an unknown key | of the part ssh |
| the kubernetes tunnel accepts and keeps both fields, and still refuses an unknown key | `answers`: `default.validate` |
| openCluster gives both fields of its tunnel to openMaster; the handle keeps neither | `cluster`: `the_ssh_of_the_tunnel_gets_its_key_and_settings_and_the_handle_keeps_neither` |
| checkTunnel of a service target accepts and keeps both fields, and only when they are given | the fields of the ssh connection are checked by ksp-base (`check_identity_file`, `check_ssh_options`, `jumps`); what ssh gets is of the part ssh |
| the same-server rule of service tunnels: every target behind one first server gives the same fields, or none | the fields of the ssh connection are checked by ksp-base (`check_identity_file`, `check_ssh_options`, `jumps`); what ssh gets is of the part ssh |
| sharedMasters opens the connection of a first server with the fields given to its first open | of the part ssh |

## test/identity-file-protect.test.js

| Case | Covered by |
| --- | --- |
| secretFiles of the ssh and Kubernetes kinds give the key files; routeKeyFiles gives those of the service tunnels | of the part inventory (`routeKeyFiles`, `otherSecretFiles`, the check of a local folder) and ksp-base (`known_hosts_files`); this part gives `secret_files` (`answers`) |
| knownHostsFiles: the absolute UserKnownHostsFile of options, ~/ expanded, never one with % or a relative one | of the part inventory (`routeKeyFiles`, `otherSecretFiles`, the check of a local folder) and ksp-base (`known_hosts_files`); this part gives `secret_files` (`answers`) |
| the UserKnownHostsFile of options is kept from local targets in the four places | of the part inventory (`routeKeyFiles`, `otherSecretFiles`, the check of a local folder) and ksp-base (`known_hosts_files`); this part gives `secret_files` (`answers`) |
| UserKnownHostsFile=/dev/null breaks nothing: the ssh target and a local target both open | of the parts ssh, local and start |
| otherSecretFiles takes identityFile of ssh entries and tunnel.identityFile of every kind in the other files | of the part inventory (`routeKeyFiles`, `otherSecretFiles`, the check of a local folder) and ksp-base (`known_hosts_files`); this part gives `secret_files` (`answers`) |
| ksproxy check refuses a local folder that holds the key of an ssh target, a Kubernetes tunnel, a service tunnel, or another file | of the part inventory (`routeKeyFiles`, `otherSecretFiles`, the check of a local folder) and ksp-base (`known_hosts_files`); this part gives `secret_files` (`answers`) |
| start skips and doctor fails a local target whose folder holds the key, with the text of a kubeconfig | of the parts local, start and commands |

## test/identity-file-start.test.js

| Case | Covered by |
| --- | --- |
| start: an ssh target opens with the key and the settings, a missing key skips its target, nothing reaches the agent | of the parts ssh and start |
| start: a Kubernetes tunnel opens with the key and the settings, a missing key skips its cluster | `replay`, 3; `cluster`: `the_ssh_of_the_tunnel_gets_its_key_and_settings_and_the_handle_keeps_neither`; the skip of a missing key is of the part start |
| doctor: the target with a missing key is SKIPPED, then FAIL with the reason, and the others are checked | `replay`, 2 |

## test/portforward-connection.test.js

| Case | Covered by |
| --- | --- |
| every key of a target of each kind is a connection field that both take, a field of both, or a field of the agent | the fields are checked by `checks::kube_connection` and `ssh_connection` (ksp-base); the sorting of the keys and port forwards are of the part inventory |
| ssh: each connection field gives the same value and the same message in a target and in a new server | the fields are checked by `checks::kube_connection` and `ssh_connection` (ksp-base); the sorting of the keys and port forwards are of the part inventory |
| ssh: passwordEnv with a StrictHostKeyChecking that would give the password to any server is refused the same in both | the fields are checked by `checks::kube_connection` and `ssh_connection` (ksp-base); the sorting of the keys and port forwards are of the part inventory |
| kubernetes: each connection field gives the same value and the same message in a target and in a new cluster | the fields are checked by `checks::kube_connection` and `ssh_connection` (ksp-base); the sorting of the keys and port forwards are of the part inventory |

## test/portforward-texts.test.js

| Case | Covered by |
| --- | --- |
| hideRoute hides hosts, addresses, paths and the word after one that names a place; plain words and the fixed reasons stay | `hideRoute`, `routeSaid` and the texts of start are of `portforward.js` and `start.js`: the parts inventory and start |
| routeSaid hides only for the route of a port forward; the texts of start name the port forward, never its server | `hideRoute`, `routeSaid` and the texts of start are of `portforward.js` and `start.js`: the parts inventory and start |
| hideRoute keeps the text of a missing secret or variable whole, also behind the heads of a route | `hideRoute`, `routeSaid` and the texts of start are of `portforward.js` and `start.js`: the parts inventory and start |

## Lines that no test runs

Line coverage of the crate (INTERFACES.md): 44 of 5,056 lines are not run.

| Where | Why |
| --- | --- |
| `cluster.rs`, `pod_stream.rs`: the closing brace after `into_data()` | a frame of a body that is no data (trailers), which these answers never have |
| `cluster.rs` (`reap`), `forward.rs` (`write(spawned_at)`) | `ps` tells no start time of a process that answered just before: it went in between |
| `gate.rs` (`manifest_refusal`), `kind.rs` (`decide`, `rule_warnings`) | no home folder: neither `HOME` nor an entry of the password file |
| `kind.rs` (`close`), `process.rs` (`watch`), `routes.rs` (the closing braces) | the side of an `if let` that has nothing to do: no handle, no runtime, no passwords, no start under way |
| `lock.rs` (`None => return false`), `reading.rs` (a "\\" at the end), `routes.rs` (`Entry::default`) | cannot happen: the index of an open word is within the words, a plain piece never ends in "\\", the entry was just found or made |
| `pod_stream.rs` (`poll_read`, `Err(_) => session.back`, the end of `drain`) | two threads in one moment: the stream fails between the two looks of one read, its user goes while data is on its way |
| `process.rs` (`setsid`) | runs in the child between fork and exec, which writes no profile |
| `routes.rs` (`Err(_) => gone`, `CLOSED` in `begin`, `None => Some(String::new())`) | the runtime goes while a start is waited for; `close_all` between two looks of another thread; a proxy whose places all went |

The paths of `-f` as 0.28.0 takes them, with no case in the JavaScript: `cases::a_state_folder_written_through_a_link_is_off_limits_and_no_rule_lifts_it`, `cases::a_manifest_root_written_through_a_link_is_the_folder_that_the_link_leads_to`, `cases::an_empty_manifest_root_is_no_folder`, `gate::tests::a_path_is_taken_as_it_is_written`.

## test/rules-at-kinds.test.js (kube)

| Case | Covered by |
| --- | --- |
| the readers of kafka, mongodb, redis, kubernetes, http and the services on http: reader | `rules_at::a_line_is_read_by_the_reader_and_words_match_a_rule` |

- private-files-protect: the private files of a session are refused in `--from-file` and `-f` whatever the roots: `the_private_files_of_a_session_are_refused_in_from_file_and_f_whatever_the_roots` (tests/cases.rs).
