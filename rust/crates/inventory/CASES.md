# Cases of the part inventory

Each test of the JavaScript files of this part, and the Rust test that covers it. `tests/answers.rs` checks the recorded answers.

## raw-inventory

| JavaScript | Test | Rust |
| --- | --- | --- |
| recorded | rawItems, forwardItems, placesOfForms, repeatedKeyProblem | `answers::raw_inventory` |

## select

Tests named alone are in `src/select/tests.rs`; `terminal::` is `tests/terminal.rs`, a real process with a pipe or a terminal.

| JavaScript | Test | Rust |
| --- | --- | --- |
| recorded | reduceKey, parseNumberSelection | `answers::select` |
| test/select.test.js | reduceKey wraps the cursor | `reduce_key_wraps_the_cursor` |
| test/select.test.js | reduceKey space toggles the item under the cursor and keeps the list sorted | `reduce_key_space_toggles_and_keeps_the_list_sorted` |
| test/select.test.js | reduceKey a selects all, then clears | `reduce_key_a_selects_all_then_clears` |
| test/select.test.js | reduceKey enter and cancel | `reduce_key_enter_and_cancel` |
| test/select.test.js | reduceKey does not mutate its input | the type: it takes `&State` |
| test/select.test.js | parseNumberSelection | `number_selection` |
| test/select.test.js | checkbox without a terminal reads a numbered answer | `without_a_terminal_a_numbered_answer_is_read`, `terminal::numbers_from_a_pipe` |
| test/select.test.js | checkbox without a terminal re-prompts once, then throws | `without_a_terminal_it_asks_once_more_then_fails` |
| test/select.test.js | checkbox without a terminal returns null at end of input | `without_a_terminal_the_end_of_input_gives_none` |
| test/select.test.js | checkbox on a terminal: keys select, enter confirms, raw mode is restored | `keys_select_enter_confirms_and_raw_mode_is_restored`, `terminal::keys_from_a_terminal_and_a_signal` |
| test/select.test.js | checkbox on a terminal leaves no listener on the input or the signals, as a host may run many pickers on one input | not ported: there are no listeners; the input and the signals are dropped with the call |
| test/select.test.js | checkbox on a terminal: a toggles all, k moves up | `a_toggles_all_and_capitals_work`, `arrows_in_both_modes_modified_arrows_k_and_newline` |
| test/select.test.js | checkbox on a terminal: q, Escape and Ctrl-C cancel and restore the terminal | `q_escape_and_ctrl_c_cancel_and_restore` |
| test/select.test.js | checkbox on a terminal: end of input cancels and restores the terminal | `end_of_input_cancels_and_restores` |
| test/select.test.js | checkbox on a terminal: an error while drawing still restores the terminal | `an_error_while_drawing_restores_the_terminal` |
| test/select-extra.test.js | reduceKey with an empty list keeps the cursor at 0 and ignores unknown keys | `reduce_key_with_an_empty_list_keeps_the_cursor_and_ignores_unknown_keys` |
| test/select-extra.test.js | terminal keys: arrow up, application-mode arrows, modified arrows, k, and newline | `arrows_in_both_modes_modified_arrows_k_and_newline` |
| test/select-extra.test.js | terminal keys: the cursor really moves (checked on the drawn screen) | `the_cursor_moves_on_the_screen` |
| test/select-extra.test.js | rows are cut to the width of a narrow terminal | `rows_are_cut_to_the_width_of_a_narrow_terminal` |
| test/select-extra.test.js | an error while redrawing after a key rejects and restores the terminal | `an_error_while_drawing_restores_the_terminal` |
| test/select-extra.test.js | a terminal that is already gone does not stop the selection from returning | `a_terminal_that_is_gone_does_not_stop_the_answer` |
| test/select-extra.test.js | SIGTERM and SIGHUP cancel the selection and the listeners are removed | `a_stop_cancels_the_selection`, `terminal::keys_from_a_terminal_and_a_signal` |
| test/select-extra.test.js | an input error rejects the selection | `an_input_error_fails_the_selection` |
| test/select-extra.test.js | numbered mode shows items without a hint as the label alone | `without_a_terminal_a_numbered_answer_is_read` |

## portforward

| JavaScript | Test | Rust |
| --- | --- | --- |
| recorded | hideRoute, routeSaid, clusterTo, clusterHost | `answers::portforward`, `random::texts_answer_as_node` |
| test/portforward-inventory.test.js | an inventory without the section is the same as before: no key, no forward, no warning | not yet: comes with `inventory` |
| test/portforward-inventory.test.js | the four forms of an entry: an ssh target, a new server, a kubernetes target, a new cluster | not yet: comes with `inventory` |
| test/portforward-inventory.test.js | the files of a new cluster: its kubeconfig, the key file and the known hosts files of its tunnel | not yet: comes with `inventory` |
| test/portforward-inventory.test.js | postgres through an entry over ssh: the same target as one with host, port and the tunnel, and the route of the entry | not yet: comes with `inventory` |
| test/portforward-inventory.test.js | a target through an entry that goes through an ssh target: the connection of that target, with its jumps | not yet: comes with `inventory` |
| test/portforward-inventory.test.js | mysql and redis take host and port from "to" too, also an IPv6 address; two targets may use one entry | not yet: comes with `inventory` |
| test/portforward-inventory.test.js | http, elasticsearch and rabbitmq keep their address, which must be the one of "to", in any letter case | not yet: comes with `inventory` |
| test/portforward-inventory.test.js | mongodb: its address is in a secret, so it is compared when the connection is made | not yet: comes with `inventory` |
| test/portforward-inventory.test.js | postgres, mysql and redis with uriEnv: the string names the server, so it is compared with "to" when the connection is made | not yet: comes with `inventory` |
| test/portforward-inventory.test.js | host or port beside uriEnv and a portforward is refused with the text of uriEnv | not yet: comes with `inventory` |
| test/portforward-inventory.test.js | the kinds that take no portforward say so, whatever else the entry holds | not yet: comes with `inventory` |
| test/portforward-inventory.test.js | every refusal of the field in a target, with its exact text | not yet: comes with `inventory` |
| test/portforward-inventory.test.js | "portforwards" inside "targets" is refused with a text of its own | not yet: comes with `inventory` |
| test/portforward-inventory.test.js | a target through a cluster: host and port from "to", and a route with the place of the entry | not yet: comes with `inventory` |
| test/portforward-inventory.test.js | forwardWarnings: an entry without localPort that no target uses, in the order of the section | not yet: comes with `inventory` |
| test/portforward-inventory.test.js | the functions of the kept entries refuse an object that validateInventory did not give | not yet: comes with `inventory` |
| test/portforward-inventory.test.js | the section: where it stands, its keys and its lists | `portforward::tests::the_section_its_keys_and_its_lists`; the list "portforward" at the top: comes with `inventory` |
| test/portforward-inventory.test.js | every refusal of an entry, with its exact text | `portforward::tests::every_refusal_of_an_entry` |
| test/portforward-inventory.test.js | one way of exactly two: an existing target or a new server or cluster, never both and never neither | `portforward::tests::one_way_of_exactly_two` |
| test/portforward-inventory.test.js | the fields of an agent are refused, not ignored, each with its own text | `portforward::tests::the_fields_of_an_agent_are_refused_each_with_its_own_text` |
| test/portforward-inventory.test.js | one set of names: the entries of both lists and the targets of every kind | `portforward::tests::one_set_of_names` |
| test/portforward-inventory.test.js | the ports: localPort and the tunnel of a new cluster share one set with the ports of the targets | `portforward::tests::local_ports_and_tunnel_ports_share_one_set_with_the_targets`; the refusal of a target after the section: comes with `inventory` |
| test/portforward-inventory.test.js | two new entries with the same kubeconfig share one cluster, named after the first, with the same tunnel | `portforward::tests::two_new_entries_with_the_same_kubeconfig_share_one_cluster` |
| test/portforward-inventory.test.js | a new cluster with the kubeconfig of a kubernetes target of the file is refused: write "target" | `portforward::tests::a_new_cluster_with_the_kubeconfig_of_a_target_is_refused` |
| test/portforward-inventory.test.js | the same-server rule: new servers, targets that an entry uses, and tunnels share one connection per first server | `portforward::tests::the_same_server_rule`; a tunnel of a target after them: comes with `inventory` |
| test/portforward-inventory.test.js | "to" through a cluster: a service or a pod by the name it has in the cluster, and every refusal | `portforward::tests::to_through_a_cluster`, `answers::portforward` |
| test/portforward-texts.test.js | hideRoute hides hosts, addresses, paths and the word after one that names a place; plain words and the fixed reasons stay | `portforward::tests::hide_route_hides_hosts_addresses_and_paths`; the reasons of a stream are of the part kube: the node rust-node-kinds |
| test/portforward-texts.test.js | routeSaid hides only for the route of a port forward; the texts of start name the port forward, never its server | `portforward::tests::route_said_hides_only_for_the_route_of_a_port_forward`; the texts of start are of the part start: the node rust-node-app |
| test/portforward-texts.test.js | hideRoute keeps the text of a missing secret or variable whole, also behind the heads of a route | `portforward::tests::hide_route_hides_hosts_addresses_and_paths` |
| test/portforward-connection.test.js | every key of a target of each kind is a connection field that both take, a field of both, or a field of the agent | needs the keys of the real kinds: the node rust-node-kinds |
| test/portforward-connection.test.js | ssh: each connection field gives the same value and the same message in a target and in a new server | needs the real kinds ssh and kubernetes: the node rust-node-kinds |
| test/portforward-connection.test.js | ssh: passwordEnv with a StrictHostKeyChecking that would give the password to any server is refused the same in both | needs the real kinds ssh and kubernetes: the node rust-node-kinds |
| test/portforward-connection.test.js | kubernetes: each connection field gives the same value and the same message in a target and in a new cluster | needs the real kinds ssh and kubernetes: the node rust-node-kinds |
