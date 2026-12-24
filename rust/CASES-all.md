# Every test file of test/ of 0.28.0, and who holds its cases

The files are those of `git ls-tree 77bf9b6 test/`. "Cases" counts the `test(` and `it(` calls written in the file.
"Held by" names the crates whose tests or CASES files name the file, in branch `rust` at b3243b58. A crate that holds a
file does not always hold each of its cases: its CASES file says which, and the last column says what is known to be
open. "-" with "left out" is a file that no Rust test is meant to hold.

How this was made: a search for the names, then a look at the files where the names of the cases were not found, partly by
reading code and not by running it. The rows of private-files*, started, trust*, vault*, allow*, block*, ssh-askpass-server,
ssh-askpass, ssh-master-askpass and guard were compared case by case, by reading. No other row without a remark was.

Tests of Rust with no file of test/ of their own, so with no row here: `start/tests/kinds_page.rs` (cases added after the
port of `--view`, in start/CASES-kinds.md), `start/tests/signals_at_questions.rs`, `screen/tests/wipe.rs` and
`secrets/tests/wipe.rs` (no copy of a secret stays in memory; Linux), with their search in `secrets/tests/search/mod.rs`.

| test/NAME.test.js | Cases | Held by | Left out, or open (who) |
| --- | --- | --- | --- |
| agent-md-extra | 11 | agent |  |
| agent-setup-doc | 12 | commands |  |
| all-projects-kinds | 3 | agent |  |
| all-projects-names | 11 | agent |  |
| all-projects | 30 | agent |  |
| allowlist-named | 53 | base | left out: one case that the Rust type makes impossible |
| allowlist | 13 | base |  |
| audit-extra | 9 | base |  |
| audit-rotate | 18 | base | complete but the default arguments, which Rust does not have |
| audit | 25 | base |  |
| block | 28 | base |  |
| broker-core | 23 | agent |  |
| broker-mcp-audit | 10 | agent, session-tests |  |
| broker-start | 20 | commands, start |  |
| broker | 46 | base, wire |  |
| browser-login | 24 | mcpkind |  |
| build-binary | 10 | - | left out: builds the Node program; comes with the release step |
| call-start | 16 | commands, start |  |
| cli-inproc | 18 | commands |  |
| cli | 15 | commands |  |
| command-block | 24 | base, data |  |
| command-engine | 15 | base |  |
| command-kind | 21 | base, data |  |
| connection-string | 26 | base | not asserted: the time bound of hiddenParts |
| control | 27 | wire |  |
| credentials-start | 5 | commands, secrets, start |  |
| credentials | 40 | base, secrets, ssh, web |  |
| cut-help | 39 | agent, base |  |
| cut-leaks | 19 | agent |  |
| cut-secret | 4 | agent |  |
| docs-contents | 3 | - | left out: the documents |
| doctor-hooks-core | 21 | http, kube, local, ssh |  |
| doctor-hooks-services | 28 | base, http |  |
| doctor-leftovers | 6 | commands, inventory, ksproxy |  |
| doctor | 27 | commands |  |
| e2e-host-values | 5 | - | left out: tests the driver of e2e/ |
| e2e-inventory | 9 | inventory |  |
| e2e-processes | 2 | - | left out: tests the driver of e2e/ |
| e2e-stream-leaks | 4 | - | left out: tests the driver of e2e/ |
| elasticsearch-kind | 15 | http |  |
| escaped-forms | 6 | base, start |  |
| examples-doc | 6 | commands |  |
| exec-extra | 6 | base |  |
| exec-input | 6 | base |  |
| exec-terminal | 10 | base, secrets | left out: keepStdout without a terminal has no form in Rust |
| exec | 11 | base |  |
| expose-command | 18 | agent, commands, ksproxy |  |
| expose-filter | 14 | agent |  |
| expose-run | 2 | agent, commands, ksproxy |  |
| expose | 11 | agent |  |
| extra-ca-env-proxy | 1 | http |  |
| extra-ca | 3 | http |  |
| file-roots | 28 | base | complete |
| free-ports | 3 | - | left out: tests a helper of the JavaScript tests |
| golden | 8 | commands, kube, local, ssh, wire |  |
| guard | 3 | - | left out: two cases test the harness of the JavaScript tests; the third guards against a warning that only Node prints (the empty stderr of `--version`: commands `help_no_arguments_and_the_version_print_to_stdout`). Rust has no such harness: one run of the workspace with a `security` and a `secret-tool` that fail first on PATH and an empty home folder called neither and left the home folder empty (ignored tests not run) |
| hidden-forms | 7 | agent, data, http |  |
| http-block | 27 | base, http |  |
| http-engine | 20 | base, http |  |
| http-kind | 14 | http |  |
| http-named | 22 | base, http |  |
| http-transport | 31 | base, http |  |
| http-tunnel | 17 | commands, http, start |  |
| http-vhost | 9 | http |  |
| http-wide | 11 | base, http |  |
| identity-file-protect | 7 | commands, inventory, kube, ssh |  |
| identity-file-start | 3 | kube, ssh, start |  |
| identity-file | 18 | kube, ssh |  |
| install-script | 25 | - | left out: install.sh and its workflow |
| inventory-access-run | 13 | commands, inventory |  |
| inventory-access | 37 | inventory |  |
| inventory-extra | 10 | inventory |  |
| inventory-secrets | 11 | inventory |  |
| inventory-targets | 23 | inventory, web |  |
| inventory | 25 | base, inventory |  |
| json-depth | 8 | base |  |
| json-place-cli | 3 | commands |  |
| json-place | 23 | base |  |
| jumps-cli | 4 | commands, ssh |  |
| jumps-inventory | 18 | base, inventory, ssh |  |
| jumps-ssh | 19 | base, ssh |  |
| jumps-start | 2 | ssh |  |
| jumps-tools | 15 | agent, ssh |  |
| kafka-block | 26 | base, data |  |
| kafka-command-named | 53 | data |  |
| kafka-kind | 22 | data, start |  |
| keychain | 10 | secrets |  |
| kind-again | 12 | - | left out: tests its own fixture; the Rust fixtures are used by rows_reconnect and reconnect_secrets |
| kind-live-projects | 6 | start |  |
| kind-live | 11 | commands, kinds, start | `stopSignals` has no function of its own in Rust: a run has one stop channel (commands `a_stop_is_seen_by_the_receivers_given_before_it_and_after_it`) |
| kinds-contract | 14 | base, kinds, local, sql, ssh |  |
| kinds-echo | 7 | base, commands, kinds, start |  |
| kube-block | 22 | base, kube |  |
| kube-extra | 19 | kube |  |
| kube-forward | 14 | kube |  |
| kube-from-file | 13 | commands, kube, start |  |
| kube-group | 14 | kube, start |  |
| kube-named | 52 | kube |  |
| kube-routes | 21 | kube |  |
| kube | 22 | kube |  |
| list-command | 30 | commands |  |
| listen-limits | 14 | session-tests, wire |  |
| listen-origin | 5 | commands, wire |  |
| listen-status | 10 | commands, wire |  |
| listen | 24 | session-tests, wire |  |
| listener-lines | 7 | wire |  |
| local-agent-md | 4 | agent |  |
| local-audit | 3 | wire | by the recorded answers (rust/answers/audit.jsonl.gz, log-format.jsonl.gz) |
| local-block | 18 | base, local |  |
| local-cli | 13 | commands |  |
| local-decide | 51 | local |  |
| local-exec | 3 | base |  |
| local-inventory | 12 | inventory, local |  |
| local-named | 27 | local |  |
| local-paths | 42 | base, local |  |
| local-programs | 54 | base, local, start |  |
| local-pseudo | 10 | agent, base |  |
| local-start | 20 | start |  |
| local-tools | 20 | agent |  |
| local | 43 | base |  |
| log-files | 6 | commands, wire |  |
| log-follow | 7 | wire |  |
| log-format-cli | 12 | commands, wire |  |
| log-format | 45 | wire |  |
| log-kind | 2 | wire |  |
| logic-docs | 10 | - | left out: docs against src/ |
| mcp-activity | 13 | mcpkind |  |
| mcp-all | 28 | agent, session-tests, start |  |
| mcp-block | 14 | base, mcpkind |  |
| mcp-client | 38 | mcpkind |  |
| mcp-direct | 18 | agent, commands, start |  |
| mcp-extra | 4 | agent |  |
| mcp-http | 38 | mcpkind |  |
| mcp-kind | 31 | mcpkind |  |
| mcp-login | 59 | mcpkind |  |
| mcp-oauth-start | 41 | commands, mcpkind, start |  |
| mcp-refused | 11 | mcpkind |  |
| mcp-rules | 18 | mcpkind |  |
| mcp-server-tools-file | 2 | - | left out: tests a stand-in server of the JavaScript tests |
| mcp-start | 15 | commands, start |  |
| mcp-stop | 17 | agent |  |
| mcp-template | 5 | commands, inventory |  |
| mcp-verbose-start | 9 | start |  |
| mcp-wide | 17 | commands, start |  |
| mcp | 15 | agent |  |
| mongodb-block | 18 | base, data |  |
| mongodb-kind | 25 | data, start |  |
| mongodb-named | 16 | data |  |
| mongodb-tunnel | 10 | data, start |  |
| oauth-client | 19 | mcpkind |  |
| oauth-discover | 29 | mcpkind |  |
| opening-line | 5 | base |  |
| output-limit-start | 1 | start |  |
| output-limit | 18 | agent |  |
| owner-ports-projects | 2 | start |  |
| owner-ports-start | 3 | start |  |
| owner-ports | 20 | start |  |
| paths-extra | 2 | base |  |
| paths | 13 | base |  |
| pod-stream | 24 | kube |  |
| portforward-cli | 14 | commands, ksproxy |  |
| portforward-cluster-start | 11 | ksproxy, start |  |
| portforward-connection | 4 | inventory, kube |  |
| portforward-flag | 3 | start |  |
| portforward-inventory | 25 | inventory |  |
| portforward-projects | 3 | commands, inventory |  |
| portforward-start | 2 | commands |  |
| portforward-texts | 3 | inventory, kube, start |  |
| portforwards-start | 8 | ksproxy, start |  |
| private-files-errors | 11 | data, kube, secrets, ssh |  |
| private-files-protect | 23 | base, kinds, kube, secrets | the two cases of the command and kubernetes rules: `kinds/tests/private_files_mac.rs` asserts the Mac answers on a Mac only, and on Linux those of Node on Linux |
| private-files-start | 8 | commands, secrets, start |  |
| projects-cli | 36 | commands |  |
| projects-hints | 5 | commands, start |  |
| projects-paths | 9 | base |  |
| projects-ports | 14 | commands, inventory, start |  |
| projects-secrets | 7 | commands, inventory, start |  |
| projects-sessions | 9 | start |  |
| protect-cli | 4 | commands |  |
| protect-inventory | 7 | inventory |  |
| protect-local | 18 | base, local |  |
| protect-start | 3 | start |  |
| rabbitmq-kind | 9 | http, start |  |
| rabbitmq-vhost | 7 | http, start |  |
| reconnect-agent | 16 | agent, wire |  |
| reconnect-cli | 25 | ksproxy, start |  |
| reconnect-kinds | 12 | start |  |
| reconnect-login | 22 | start |  |
| reconnect-projects | 3 | start |  |
| reconnect-review | 12 | start |  |
| reconnect-secrets | 21 | start |  |
| reconnect-start | 57 | start |  |
| reconnect-tunnel | 12 | ssh, start |  |
| redis-block | 21 | base, data |  |
| redis-kind | 12 | data |  |
| redis-named | 18 | data |  |
| redis-tunnel | 10 | commands, data, start |  |
| redis-uri-env | 20 | base, data |  |
| refused-many | 3 | start |  |
| refused-start | 10 | start |  |
| refused-status | 6 | commands |  |
| release-workflow | 5 | - | left out: the release workflow |
| resp-engine | 15 | base |  |
| review-audit | 5 | wire | by the recorded answers (rust/answers/audit.jsonl.gz, log-format.jsonl.gz) |
| review-cli | 5 | commands |  |
| review-hook-order | 2 | agent |  |
| review-inventory | 9 | inventory |  |
| review-local | 11 | local |  |
| review-socket | 19 | wire |  |
| review-start | 15 | start |  |
| review-tools | 21 | agent, ssh |  |
| review | 12 | wire |  |
| rule-tester | 21 | start |  |
| rules-at-kinds | 4 | base, data, http, kube, local, mcpkind, sql, ssh |  |
| rules-cli | 4 | commands |  |
| rules-history-boundary | 2 | web |  |
| rules-history-start | 2 | commands, start |  |
| rules-history | 13 | web |  |
| rules-id | 6 | base |  |
| rules-local | 9 | base, local |  |
| rules-syntax | 22 | base, ssh | left out: the flag i group cases are not ported |
| secret-command | 24 | secrets |  |
| secret-file | 26 | base, secrets |  |
| secret-like | 10 | base, secrets |  |
| secret-source-objects | 34 | secrets |  |
| secret-sources | 48 | base, secrets |  |
| secret-texts | 7 | screen, secrets, web |  |
| secret-wiring | 4 | data, http, secrets |  |
| secrets-cli | 71 | commands, secrets |  |
| secrets-from-file | 16 | commands, secrets |  |
| select-extra | 9 | inventory |  |
| select | 15 | inventory |  |
| self | 8 | base, ksproxy, web |  |
| server-change-start | 3 | start |  |
| server-change | 3 | base |  |
| session-extra | 8 | base |  |
| session | 7 | base |  |
| site | 1 | - | left out: the site |
| spans-corpus | 7 | base, kinds | all 7 (kinds/tests/spans_corpus.rs) |
| spans | 15 | base |  |
| sql-block | 26 | base, sql |  |
| sql-env-open | 3 | sql, start |  |
| sql-kinds | 26 | sql |  |
| sql-named | 16 | sql |  |
| sql-numbers | 16 | sql |  |
| sql-reader | 24 | sql |  |
| sql-session | 6 | sql, start |  |
| sql-tunnel | 12 | sql, start |  |
| sql-uri-env | 34 | base, sql, start |  |
| sql-user-env | 15 | base, sql, start |  |
| sqlite-extra-ca | 4 | sql, start |  |
| sqlite-kind | 32 | sql |  |
| sqlite-start | 7 | sql, start |  |
| ssh-askpass-server | 43 | ssh |  |
| ssh-askpass | 13 | ssh |  |
| ssh-block | 26 | base, ssh |  |
| ssh-connection-words | 3 | ssh |  |
| ssh-extra | 5 | base, ssh |  |
| ssh-init-run | 13 | ssh |  |
| ssh-init-start | 10 | ssh |  |
| ssh-init | 30 | ssh |  |
| ssh-master-askpass | 21 | ssh |  |
| ssh-master-pid | 12 | ssh |  |
| ssh-master-route | 9 | ssh |  |
| ssh-master-timing | 6 | ssh |  |
| ssh-named | 20 | ssh |  |
| ssh-password-reconnect | 8 | ssh |  |
| ssh-password-routes | 20 | ssh, start |  |
| ssh-password-start | 38 | ssh, start |  |
| ssh-password-tunnels | 21 | ssh |  |
| ssh-password | 23 | base, ssh |  |
| ssh | 6 | base, ssh |  |
| stale-order | 1 | start |  |
| start-ids | 20 | start |  |
| start-inproc | 33 | start |  |
| start-inproc2 | 6 | start |  |
| start-interactive-cli | 10 | commands, ksproxy, screen |  |
| start-lines | 11 | start |  |
| start-live | 26 | start | left out: one case, a difference of DIFFERENCES.md (a resize) |
| start-logs | 9 | start |  |
| start-many-order | 4 | start |  |
| start-many | 46 | start |  |
| start-no-connection | 1 | start |  |
| start-no-listen | 5 | commands | on the list of rust-start |
| start-rule-tester | 2 | ksproxy, start |  |
| start-said | 1 | start |  |
| start-screen-boxes | 15 | screen |  |
| start-screen-connect | 3 | screen |  |
| start-screen-control | 52 | screen |  |
| start-screen-keys | 17 | screen |  |
| start-screen-places | 1 | screen |  |
| start-screen-state | 16 | screen |  |
| start-screen-term | 23 | screen |  |
| start-screen-view | 24 | screen |  |
| start-screen | 1 | screen |  |
| start-sources | 31 | commands, start |  |
| start-table | 12 | start |  |
| start-units | 22 | start | left out, with the reason in start/CASES.md: `emptyDirectory` past an entry that it cannot remove (the tests run as root) |
| start-web-secrets | 12 | start |  |
| start-web | 19 | commands, ksproxy, start |  |
| start | 24 | start |  |
| started | 48 | base, commands, kube, ksproxy, local, mcpkind, ssh | not written, with the reason in base/CASES.md: another process that removes the old list |
| steady | 3 | - | left out: tests the harness of the JavaScript tests |
| target-count | 5 | base |  |
| terminal | 54 | base, secrets |  |
| token | 32 | commands, wire |  |
| tools-extra | 18 | agent, ssh |  |
| tools | 42 | agent, ssh |  |
| trust-cli | 5 | commands |  |
| trust-doctor | 7 | commands |  |
| trust-inventory | 6 | inventory |  |
| trust-sql | 9 | base, commands, sql, start |  |
| trust-start | 12 | start |  |
| trust | 29 | base | left out: the two cases of a Node without setDefaultCACertificates and the double of the file system |
| tunnel-inventory | 15 | base, inventory, ssh |  |
| tunnel-open | 42 | ssh, start |  |
| tunnel-route | 13 | ssh |  |
| tunnel-run-open | 12 | ssh, start |  |
| tunnel-run-start | 7 | ssh |  |
| tunnel-run | 19 | ssh |  |
| tunnel-start | 19 | ssh |  |
| tunnel-stream | 35 | ssh |  |
| unique-names-cli | 4 | commands |  |
| unknown-kind | 3 | commands |  |
| validate | 24 | commands |  |
| vault-access | 63 | secrets |  |
| vault | 20 | base, secrets |  |
| warn-message | 2 | ksproxy, web |  |
| web-data | 37 | web |  |
| web-fields | 13 | web |  |
| web-page-commands | 17 | - | left out: the JavaScript of the page goes into the program unchanged |
| web-page-dom | 9 | - | left out: the JavaScript of the page goes into the program unchanged |
| web-page-dropdown | 14 | - | left out: the JavaScript of the page goes into the program unchanged |
| web-page-json | 2 | - | left out: the JavaScript of the page goes into the program unchanged |
| web-page-marks | 9 | - | left out: the JavaScript of the page goes into the program unchanged |
| web-page-pager | 8 | - | left out: the JavaScript of the page goes into the program unchanged |
| web-page-panels | 6 | - | left out: the JavaScript of the page goes into the program unchanged |
| web-page-pretty | 18 | - | left out: the JavaScript of the page goes into the program unchanged |
| web-page-process | 10 | web |  |
| web-page-rules | 8 | - | left out: the JavaScript of the page goes into the program unchanged |
| web-page-run | 41 | web |  |
| web-page-safety | 18 | ksproxy, web |  |
| web-page-store | 21 | - | left out: the JavaScript of the page goes into the program unchanged |
| web-page-test-parts | 11 | - | left out: the JavaScript of the page goes into the program unchanged |
| web-page-test-popup | 22 | - | left out: the JavaScript of the page goes into the program unchanged |
| web-page-test-views | 22 | - | left out: the JavaScript of the page goes into the program unchanged |
| web-page-theme | 5 | - | left out: the JavaScript of the page goes into the program unchanged |
| web-page-views | 50 | - | left out: the JavaScript of the page goes into the program unchanged |
| web-process-real | 14 | ksproxy, web |  |
| web-process | 31 | web |  |
| web-server | 29 | web |  |
| web-state-parts | 14 | local, web |  |
| web-state | 33 | web |  |
| web-tester-route | 9 | web |  |
