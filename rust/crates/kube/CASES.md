# The cases of the JavaScript tests of the part kube

- `replay` is `tests/replay.rs`: every call that the JavaScript tests make to the kind, with the files that were there, against what Node answered (`tests/cases/record.sh`). The number is how many different calls.
- `answers` is `tests/answers.rs`: the recorded answers of `rust/answers/`, which hold the calls of these tests to the functions of `cluster.js`, `index.js` and `routes.js`.
- `routes` is `tests/routes.rs`, `contract` is `tests/contract.rs`, `random` is `tests/random.rs` (random calls against Node; `KSPROXY_RANDOM` names a folder with more of them).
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
| portListening | waits: the step cluster |
| openCluster and closeCluster with the stub | waits: the step cluster |
| openCluster reports auth when the proxy answers 401 | waits: the step cluster |
| openCluster reports fail for a 500 answer | waits: the step cluster |
| openCluster fails for a missing kubeconfig | waits: the step cluster |
| openCluster fails when the port is already in use | waits: the step cluster |
| openCluster opens and closes a tunnel first | waits: the step cluster |
| closeCluster stops the tunnel by the pid that open kept when the exit hangs | waits: the step cluster |
| openCluster reports a tunnel failure | waits: the step cluster |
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
| the proxy of a cluster is started with the lock that its block list leaves | `answers`; waits: the step cluster |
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
| a manifest whose file type cannot be read is refused as not a single file | `answers` |
| portListening: a connection that met itself, as loopback can do at a port of the ephemeral range, is no answer | waits: the step cluster |
| portListening gives up when the connection stays silent past the timeout | waits: the step cluster |
| probeVersion answers fail when the server never replies | waits: the step cluster |
| closeCluster accepts a missing handle and does nothing | waits: the step cluster |
| closeCluster sends SIGKILL to a proxy that ignores SIGTERM | waits: the step cluster |
| closeCluster signals a proxy that stays up past the grace period with SIGTERM first, then SIGKILL | waits: the step cluster |
| closeCluster does not signal a proxy that already exited | waits: the step cluster |
| closeCluster never throws, whatever fails while closing | waits: the step cluster |
| closeCluster removes the pid file | waits: the step cluster |
| openCluster reports a kubectl that cannot be started | waits: the step cluster |
| openCluster reports the system error when its log file cannot be created | waits: the step cluster |
| reapStaleProxies leaves a proxy alone when it cannot be signalled, and still removes the record | waits: the step cluster |
| reapStaleProxies escalates to SIGKILL when SIGTERM does not end the proxy in time, both to the proxy alone | waits: the step cluster |
| reapStaleProxies: a proxy in a group, whose record says group, gets SIGTERM alone and the SIGKILL with its group | waits: the step cluster |
| reapStaleProxies survives a failing SIGKILL | waits: the step cluster |
| reapStaleProxies stops a proxy whose command line is only the recorded program name | waits: the step cluster |
| reapStaleProxies leaves a process with hidden arguments alone without a recorded name, or with another name | waits: the step cluster |
| reapStaleProxies tolerates a record it cannot read or remove | waits: the step cluster |

## test/kube-from-file.test.js

| Case | Covered by |
| --- | --- |
| the gate accepts create configmap with --from-file in every form kubectl reads | `answers`; `cases`: `the_gate_accepts_a_from_file_in_every_form_that_kubectl_reads` |
| the gate refuses a --from-file without a path, outside create configmap, or in another form | `cases`: `the_gate_refuses_a_from_file_without_a_path_outside_create_configmap_or_in_another_form` |
| manifestRoots never opens --from-file, and fileRoots never opens -f, --filename or --patch-file | `answers` |
| --from-env-file, --template, -k and secrets keep their refusals, with fileRoots and with allow any | `replay`, 6 |
| decideKube gives the gate the fileRoots, the protected list and the problem of the target, and its rules come after | `replay`, 9 |
| open keeps whether the protected files were unknown, and record adds the three fields only for a target with fileRoots | `replay`, 4; waits: the step cluster |
| forCheck gives the target as a session records it, and never refuses | `replay`, 4 |
| the agent text says what --from-file takes, or that it is refused | `cases`: `the_notes_say_what_from_file_takes_or_that_it_is_refused` |
| a session runs create configmap with a file and a folder inside fileRoots, unchanged, and refuses one outside without running | `replay`, 10; waits: the step cluster |
| ksproxy check --kube decides --from-file as a session does, with and without a tunnel | `replay`, 21 |
| a comma or a double quote in a --from-file value is refused before its form, and a relative path or a ".." part after it | `cases`: `a_comma_or_a_quote_is_refused_before_the_form_and_a_relative_path_after_it` |
| the two inputs of the review are refused at the gate and by ksproxy check, with allow any | `replay`, 9 |
| ksproxy check kube allows a file under a root named .kube inside another root, in both orders of the roots | `replay`, 9 |

## test/kube-group.test.js

| Case | Covered by |
| --- | --- |
| a Ctrl-C to the group of the screen leaves the proxy of a start in it alive, and the stop of that start ends it | waits: the step cluster |
| a start in the screen that fails half way, with its cluster up, ends the proxy | waits: the step cluster |
| a proxy that a killed screen left is found by its pid file and stopped by the next start, as before | `replay`, 2; waits: the step cluster |
| closeCluster of a proxy of the screen: SIGTERM to the proxy alone, so that a browser it opened lives on | waits: the step cluster |
| closeCluster of a proxy of the screen that stays up after SIGTERM: the SIGKILL goes to its whole group | waits: the step cluster |
| closeCluster of a proxy of ksproxy start: SIGTERM and SIGKILL go to the proxy alone, as before | waits: the step cluster |
| the close limit of a cluster kills the proxy of the screen with its group, and that of ksproxy start alone | waits: the step cluster |
| reapStaleProxies: a stale proxy of the screen that stays up after SIGTERM gets the SIGKILL with its whole group | waits: the step cluster |
| a Ctrl-C at the terminal while the proxy starts ends it at once, with the lines of before: SKIPPED, it did not start | waits: the step cluster |
| a Ctrl-C at the terminal while the proxy is probed ends it at once, with the lines of before | waits: the step cluster |
| ksproxy start runs its proxy in its own process group, which holds the terminal, as before; its pid file names no group | waits: the step cluster |
| a SIGTERM to ksproxy start alone while the proxy is probed reaches the proxy only at the close, as before | waits: the step cluster |
| a stop of a start in the screen while the proxy starts ends it at once: a SIGINT to its group, it did not start | waits: the step cluster |
| a stop of a start in the screen while the proxy is probed ends it at once | waits: the step cluster |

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
| the proxy of a cluster rejects the paths its own rules do not open, at the open and at a reconnect | `answers`; waits: the step cluster |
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
| routeMasters: a host of a cluster goes to the forwards, every other to the ssh connections; closeAll closes both | `routes`: `an_open_again_that_keeps_a_proxy_wins_over_a_check_that_began_before_it` |
| the texts of a route through a cluster, its places, and the warning of a cluster on which an agent may move it | `routes`: `one_health_answer_serves_every_check_for_the_reuse_time_of_a_round` |
| forwardsAgain: the result of a reconnect of a cluster, and a WARN when its forwards did not open again | `routes`: `the_texts_of_a_route_its_places_and_the_warning_of_a_cluster_that_an_agent_may_move` |
| openAgain that keeps a proxy that answers wins over a check that began before it | `routes`: `a_reconnect_whose_forwards_did_not_open_again_is_a_warning` |
| one health answer serves every check of a proxy for ASK_REUSE_MS of the same round, also one still waiting | `routes`: `routes_answer_as_node` |

## test/kube-forward.test.js

| Case | Covered by |
| --- | --- |
| forwardAcceptPaths opens only what the streams of the places need, each path once | waits: the step forward |
| openForwardProxy starts kubectl proxy on a socket file, in a group of its own, with no kuberc; close ends it all | waits: the step forward |
| openForwardProxy with version: GET /version passes too and is the first answer; an answer that is no version, or a missing kubeconfig, is said without a path | waits: the step forward |
| openForwardProxy replaces a socket file left by an earlier run, and gives the reason of a bad first answer | waits: the step forward |
| openForwardProxy fails, and leaves nothing, when kubectl exits, is missing, or does not listen in time | waits: the step forward |
| openForwardProxy: a stop while the proxy starts ends the start at once and leaves nothing; one before it starts nothing | waits: the step forward |
| openForwardProxy writes the pid file of the proxy before it asks ps for its start time | waits: the step forward |
| with ownTunnel (doctor, whose folder goes) a proxy that did not start is told by the last lines of its log, with nothing to hide | waits: the step forward |
| closeForwardProxy kills a proxy that ignores SIGTERM within its limit | waits: the step forward |
| closeForwardProxy signals the proxy alone when its group is gone | waits: the step forward |
| reapStaleProxies stops a proxy of the forwards that a killed run left, by its pid file | waits: the step forward |
| a proxy of the forwards that a killed run left and that stays up after SIGTERM gets the SIGKILL with its whole group | waits: the step forward |
| openForwardProxy gives a failure, and leaves nothing, when a step throws; closeForwardProxy never throws | waits: the step forward |
| with its own tunnel, a port of the tunnel that something holds already stops the open before ssh runs, and gets no connection | waits: the step forward |

## test/pod-stream.test.js

| Case | Covered by |
| --- | --- |
| findPod: the first ready pod of the selector by name, and the port that the name of the target port gives | waits: the step pod-stream |
| findPod: a number as target port, none (the port itself), a named pod, and every fixed refusal | waits: the step pod-stream |
| apiGet: a proxy that is gone, one that does not answer in time, and an answer that is too large | waits: the step pod-stream |
| a stream: bytes both ways, 1 byte, 1 MiB, and what was written before it was up; the port of the pod is asked | waits: the step pod-stream |
| the end of what is written does not close the stream: what the far end still sends comes back, then the end | waits: the step pod-stream |
| the far end closes: the stream ends without an error, and exited has no reason | waits: the step pod-stream |
| failures: a fixed reason on the stream and in exited, never the text of the cluster | waits: the step pod-stream |
| a find that fails gives its fixed reason; an upgrade that never comes is too slow | waits: the step pod-stream |
| destroyed before it is up: nothing is opened, a write waiting is let go, and exited has no reason | waits: the step pod-stream |
| frameReader: a frame in two pieces, a long length, a message in pieces, and every broken frame | waits: the step pod-stream |
| clientFrame: masked, with each form of the length; errorReason: two fixed texts | waits: the step pod-stream |
| backpressure: a reader that waits pauses the socket, and nothing is lost | waits: the step pod-stream |
| a far end that stops reading: a write waits for room, and is let go when the socket goes | waits: the step pod-stream |
| a far end that does not answer the close: the socket is destroyed after the grace time | waits: the step pod-stream |
| apiGet: a body cut off before its end is the proxy that went away; a server that trickles is too slow | waits: the step pod-stream |
| a close of the server is answered, and a socket it never ends is destroyed after the grace time | waits: the step pod-stream |
| an answer 101 whose accept is not the one of the key is refused | waits: the step pod-stream |
| a stream destroyed while its upgrade ends: the socket that comes is destroyed, nothing is sent | waits: the step pod-stream |
| frameReader: reserved bits and op codes, a long control frame, a new message inside one in pieces | waits: the step pod-stream |
| pings: only the latest one is answered, and none while more than 64 KiB wait to be sent; at the drain the latest is | waits: the step pod-stream |
| frameReader: a piece of a message over the limit is refused once its head is read, before its body comes | waits: the step pod-stream |
| frameReader: a frame that comes a byte at a time is held in a few buffers, not one for each byte | waits: the step pod-stream |
| frameReader: a message in many small pieces, empty ones too, waits in a few buffers, not one for each piece | waits: the step pod-stream |
| a socket that closes in the middle of a frame or of a message in pieces: the reason is a broken protocol | waits: the step pod-stream |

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
| the ssh kind accepts and keeps both fields, keeps them out of its record, and still refuses an unknown key | waits: the step cluster |
| the kubernetes tunnel accepts and keeps both fields, and still refuses an unknown key | `answers`: `default.validate` |
| openCluster gives both fields of its tunnel to openMaster; the handle keeps neither | waits: the step cluster |
| checkTunnel of a service target accepts and keeps both fields, and only when they are given | the fields of the ssh connection are checked by ksp-base (`check_identity_file`, `check_ssh_options`, `jumps`); what ssh gets is of the part ssh |
| the same-server rule of service tunnels: every target behind one first server gives the same fields, or none | the fields of the ssh connection are checked by ksp-base (`check_identity_file`, `check_ssh_options`, `jumps`); what ssh gets is of the part ssh |
| sharedMasters opens the connection of a first server with the fields given to its first open | waits: the step cluster |

## test/identity-file-protect.test.js

| Case | Covered by |
| --- | --- |
| secretFiles of the ssh and Kubernetes kinds give the key files; routeKeyFiles gives those of the service tunnels | of the part inventory (`routeKeyFiles`, `otherSecretFiles`, the check of a local folder) and ksp-base (`known_hosts_files`); this part gives `secret_files` (`answers`) |
| knownHostsFiles: the absolute UserKnownHostsFile of options, ~/ expanded, never one with % or a relative one | of the part inventory (`routeKeyFiles`, `otherSecretFiles`, the check of a local folder) and ksp-base (`known_hosts_files`); this part gives `secret_files` (`answers`) |
| the UserKnownHostsFile of options is kept from local targets in the four places | of the part inventory (`routeKeyFiles`, `otherSecretFiles`, the check of a local folder) and ksp-base (`known_hosts_files`); this part gives `secret_files` (`answers`) |
| UserKnownHostsFile=/dev/null breaks nothing: the ssh target and a local target both open | waits: the step cluster |
| otherSecretFiles takes identityFile of ssh entries and tunnel.identityFile of every kind in the other files | of the part inventory (`routeKeyFiles`, `otherSecretFiles`, the check of a local folder) and ksp-base (`known_hosts_files`); this part gives `secret_files` (`answers`) |
| ksproxy check refuses a local folder that holds the key of an ssh target, a Kubernetes tunnel, a service tunnel, or another file | of the part inventory (`routeKeyFiles`, `otherSecretFiles`, the check of a local folder) and ksp-base (`known_hosts_files`); this part gives `secret_files` (`answers`) |
| start skips and doctor fails a local target whose folder holds the key, with the text of a kubeconfig | waits: the step cluster |

## test/identity-file-start.test.js

| Case | Covered by |
| --- | --- |
| start: an ssh target opens with the key and the settings, a missing key skips its target, nothing reaches the agent | waits: the step cluster |
| start: a Kubernetes tunnel opens with the key and the settings, a missing key skips its cluster | `replay`, 3; waits: the step cluster |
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
