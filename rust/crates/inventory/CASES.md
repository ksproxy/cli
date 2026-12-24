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
| review | the picker reads nothing after its answer: what is typed next is the next question's, at once or much later | `terminal::what_is_typed_after_the_picker_is_the_next_question_s` |
| new | a choice is digits alone | `select::tests::a_choice_is_digits_alone` |
| new | the picker pulls its input: what is behind the piece that ends it stays in the source; one dropped or stopped takes nothing | `select::tests::a_piece_behind_the_one_that_ends_the_picker_stays_in_the_source`, `a_picker_that_is_dropped_or_stopped_takes_nothing`, `an_error_and_an_end_of_a_source_are_as_those_of_a_channel` |
| new | CR and LF in two pieces; a last line without an end | `select::tests::a_line_feed_of_its_own_piece_ends_the_line_of_the_carriage_return_only`, `a_last_line_without_an_end_is_read_once` |
| new | a signal during the wait for input | `select::tests::a_signal_does_not_end_the_wait_for_input`, `the_end_of_the_picker_ends_the_wait_also_with_input_there` |
| new | rows are cut to the width of the real terminal | `terminal::the_rows_are_cut_to_the_width_of_the_terminal` |

## portforward

| JavaScript | Test | Rust |
| --- | --- | --- |
| recorded | hideRoute, routeSaid, clusterTo, clusterHost | `answers::portforward`, `random::texts_answer_as_node` |
| test/portforward-inventory.test.js | an inventory without the section is the same as before: no key, no forward, no warning | `replay` (8 inventories) |
| test/portforward-inventory.test.js | the four forms of an entry: an ssh target, a new server, a kubernetes target, a new cluster | `replay` (2 inventories) |
| test/portforward-inventory.test.js | the files of a new cluster: its kubeconfig, the key file and the known hosts files of its tunnel | `replay` (2 inventories) |
| test/portforward-inventory.test.js | postgres through an entry over ssh: the same target as one with host, port and the tunnel, and the route of the entry | `replay` (4 inventories) |
| test/portforward-inventory.test.js | a target through an entry that goes through an ssh target: the connection of that target, with its jumps | `replay` (8 inventories) |
| test/portforward-inventory.test.js | mysql and redis take host and port from "to" too, also an IPv6 address; two targets may use one entry | `replay` (2 inventories) |
| test/portforward-inventory.test.js | http, elasticsearch and rabbitmq keep their address, which must be the one of "to", in any letter case | `replay` (12 inventories) |
| test/portforward-inventory.test.js | mongodb: its address is in a secret, so it is compared when the connection is made | `replay` (2 inventories) |
| test/portforward-inventory.test.js | postgres, mysql and redis with uriEnv: the string names the server, so it is compared with "to" when the connection is made | `replay` (8 inventories) |
| test/portforward-inventory.test.js | host or port beside uriEnv and a portforward is refused with the text of uriEnv | `replay` (4 inventories) |
| test/portforward-inventory.test.js | the kinds that take no portforward say so, whatever else the entry holds | `replay` (14 inventories) |
| test/portforward-inventory.test.js | every refusal of the field in a target, with its exact text | `replay` (16 inventories) |
| test/portforward-inventory.test.js | "portforwards" inside "targets" is refused with a text of its own | `replay` (6 inventories) |
| test/portforward-inventory.test.js | a target through a cluster: host and port from "to", and a route with the place of the entry | `replay` (2 inventories) |
| test/portforward-inventory.test.js | forwardWarnings: an entry without localPort that no target uses, in the order of the section | `replay` (2 inventories) |
| test/portforward-inventory.test.js | the functions of the kept entries refuse an object that validateInventory did not give | `replay` (2 inventories) |
| test/portforward-inventory.test.js | the section: where it stands, its keys and its lists | `portforward::tests::the_section_its_keys_and_its_lists`, `replay` (12 inventories) |
| test/portforward-inventory.test.js | every refusal of an entry, with its exact text | `portforward::tests::every_refusal_of_an_entry` |
| test/portforward-inventory.test.js | one way of exactly two: an existing target or a new server or cluster, never both and never neither | `portforward::tests::one_way_of_exactly_two` |
| test/portforward-inventory.test.js | the fields of an agent are refused, not ignored, each with its own text | `portforward::tests::the_fields_of_an_agent_are_refused_each_with_its_own_text` |
| test/portforward-inventory.test.js | one set of names: the entries of both lists and the targets of every kind | `portforward::tests::one_set_of_names` |
| test/portforward-inventory.test.js | the ports: localPort and the tunnel of a new cluster share one set with the ports of the targets | `portforward::tests::local_ports_and_tunnel_ports_share_one_set_with_the_targets`, `replay` (20 inventories) |
| test/portforward-inventory.test.js | two new entries with the same kubeconfig share one cluster, named after the first, with the same tunnel | `portforward::tests::two_new_entries_with_the_same_kubeconfig_share_one_cluster` |
| test/portforward-inventory.test.js | a new cluster with the kubeconfig of a kubernetes target of the file is refused: write "target" | `portforward::tests::a_new_cluster_with_the_kubeconfig_of_a_target_is_refused` |
| test/portforward-inventory.test.js | the same-server rule: new servers, targets that an entry uses, and tunnels share one connection per first server | `portforward::tests::the_same_server_rule`, `replay` (18 inventories) |
| test/portforward-inventory.test.js | "to" through a cluster: a service or a pod by the name it has in the cluster, and every refusal | `portforward::tests::to_through_a_cluster`, `answers::portforward` |
| test/portforward-texts.test.js | hideRoute hides hosts, addresses, paths and the word after one that names a place; plain words and the fixed reasons stay | `portforward::tests::hide_route_hides_hosts_addresses_and_paths`; the reasons of a stream are of the part kube: the node rust-node-kinds |
| test/portforward-texts.test.js | routeSaid hides only for the route of a port forward; the texts of start name the port forward, never its server | `portforward::tests::route_said_hides_only_for_the_route_of_a_port_forward`; the texts of start are of the part start: the node rust-node-app |
| test/portforward-texts.test.js | hideRoute keeps the text of a missing secret or variable whole, also behind the heads of a route | `portforward::tests::hide_route_hides_hosts_addresses_and_paths` |
| test/portforward-connection.test.js | every key of a target of each kind is a connection field that both take, a field of both, or a field of the agent | needs the keys of the real kinds: the node rust-node-kinds |
| test/portforward-connection.test.js | ssh: each connection field gives the same value and the same message in a target and in a new server | `replay` (72 inventories) |
| test/portforward-connection.test.js | ssh: passwordEnv with a StrictHostKeyChecking that would give the password to any server is refused the same in both | `replay` (6 inventories) |
| test/portforward-connection.test.js | kubernetes: each connection field gives the same value and the same message in a target and in a new cluster | `replay` (44 inventories) |
| new | the head before a missing secret takes a plain name only | `portforward::tests::only_a_plain_name_of_port_forwards_stands_before_a_missing_secret` |
| new | an entry that is not there wrote no old field | `portforward::tests::nothing_written_holds_no_old_field` |

## inventory

`replay` is `tests/replay.rs`: each inventory that the JavaScript tests give (`tests/cases/record.sh`, written down with the name of the test), with what Node answers for every function of the inventory and of its port forwards, text for text; the kinds are stand-ins that give back what the kinds of Node answered, and a call that is not written down fails. So a rule that a kind has is checked here only as far as the inventory hands the entry to it; the rule itself is a test of the kind (the node rust-node-kinds). A reviewer's address is checked by `ksp_base::checks::check_service_url`, as in every run of the program.

The recorded answers of `validateInventory` (5,175 calls) need the kinds, so they are in `replay::the_recorded_answers_of_validate` and not in `tests/answers.rs`: `tests/cases/make.mjs answers` writes down what the kinds answer on each call, and the test compares what Rust gives with rust/answers/ itself. 5,070 are compared; 105 have an input that JSON cannot hold (`undefined` and the like), which no inventory file can give.

Beside the tests: 240,000 inventories with one random change, one case in eight with random addresses in every field that takes one (`tests/cases/mutate.mjs`), of which 1,200 are kept and run.

| JavaScript | Test | Rust |
| --- | --- | --- |
| recorded | sampleInventory | `replay::the_sample_of_init_is_that_of_node` |
| test/inventory.test.js | sample inventory is valid and normalised | `replay` (1 inventories) |
| test/inventory.test.js | defaults: allow, description, manifestRoots, tunnel | `replay` (1 inventories) |
| test/inventory.test.js | allow "any" is preserved | `replay` (1 inventories) |
| test/inventory.test.js | empty and ssh-only inventories | `replay` (2 inventories) |
| test/inventory.test.js | top level must be an object | `replay` (1 inventories) |
| test/inventory.test.js | unknown keys are errors | `replay` (3 inventories) |
| test/inventory.test.js | name rules | `replay` (4 inventories) |
| test/inventory.test.js | the same name under two kinds is refused, and two different names are accepted | `replay` (2 inventories) |
| test/inventory.test.js | host rules | `replay` (3 inventories) |
| test/inventory.test.js | port rules | `replay` (6 inventories) |
| test/inventory.test.js | tunnel.remote rule | `replay` (1 inventories) |
| test/inventory.test.js | allow rules | `replay` (4 inventories) |
| test/inventory.test.js | kubeconfig must be absolute | `replay` (2 inventories) |
| test/inventory.test.js | errors name the kind and entry | `replay` (2 inventories) |
| test/inventory.test.js | loadInventory | `replay` (3 inventories), `inventory::tests::only_a_regular_file_of_at_most_4_mib_is_read` |
| test/inventory.test.js | tunnel.remote port must be 1 to 65535 | `replay` (4 inventories) |
| test/inventory.test.js | loadInventory says the line and column of the mistake, and nothing else, when the place is known | `replay` (1 inventories), `inventory::tests::a_text_that_is_no_json_gives_the_place_and_nothing_of_the_file` |
| test/inventory.test.js | loadInventory says no place when the scan finds none | `replay` (2 inventories), `inventory::tests::a_text_that_is_no_json_gives_the_place_and_nothing_of_the_file` |
| test/inventory.test.js | loadInventory never shows text of the file next to the mistake, not even 3 characters of a secret | `replay` (6 inventories), `inventory::tests::a_text_that_is_no_json_gives_the_place_and_nothing_of_the_file` |
| test/inventory.test.js | one name under two kinds that have a flag is refused, and the first holder is named | `replay` (2 inventories) |
| test/inventory.test.js | one name under two kinds, one of them a kind that has no flag, is refused | `replay` (2 inventories) |
| test/inventory.test.js | one name under three kinds names the first holder, in the order of the kinds | `replay` (2 inventories) |
| test/inventory.test.js | two targets of one kind with one name give the text without a holder | `replay` (1 inventories) |
| test/inventory.test.js | different names under different kinds are accepted, and so is a reviewer name that is a target name | `replay` (2 inventories) |
| test/inventory.test.js | the same name in the default inventory and in a project file, and in two project files, loads | `replay` (1 inventories) |
| test/inventory-extra.test.js | an ssh or kubernetes section that is not an array is rejected by name | `replay` (2 inventories) |
| test/inventory-extra.test.js | an entry that is not an object is rejected with its position | `replay` (2 inventories) |
| test/inventory-extra.test.js | a description that is not a string is rejected | `replay` (1 inventories) |
| test/inventory-extra.test.js | a kubeconfig that is missing, empty or not a string is rejected | `replay` (3 inventories) |
| test/inventory-extra.test.js | a tunnel that is not an object is rejected | `replay` (2 inventories) |
| test/inventory-extra.test.js | a tunnel remote that is missing or not a string is rejected as host:port | `replay` (4 inventories) |
| test/inventory-extra.test.js | manifestRoots must be an array of absolute paths | `replay` (2 inventories) |
| test/inventory-extra.test.js | loadInventory reads only a regular file of at most 4 MiB: a named pipe, the pipe of a process substitution or a device is refused at once | `inventory::tests::only_a_regular_file_of_at_most_4_mib_is_read`; a `/dev/fd` pipe is `ksp_base::trust` |
| test/inventory-extra.test.js | a valid tunnel and manifest roots are kept | `replay` (1 inventories) |
| test/inventory-extra.test.js | loadInventory reports a path that exists but cannot be read as a file | `inventory::tests::only_a_regular_file_of_at_most_4_mib_is_read` |
| test/inventory-secrets.test.js | without the key secrets, inventory.secrets is an empty object | `replay` (2 inventories) |
| test/inventory-secrets.test.js | a command for a variable that a target or a reviewer uses is kept | `replay` (3 inventories) |
| test/inventory-secrets.test.js | the kept command is a copy, not the raw list | `replay` (1 inventories) |
| test/inventory-secrets.test.js | secrets must be an object | `replay` (3 inventories) |
| test/inventory-secrets.test.js | a key must be a variable name, and is never repeated | `replay` (2 inventories) |
| test/inventory-secrets.test.js | a key that the session needs is refused | `replay` (1 inventories) |
| test/inventory-secrets.test.js | an entry must be an object with only command | `replay` (3 inventories) |
| test/inventory-secrets.test.js | a command must be 1 to 32 non-empty strings | `replay` (9 inventories) |
| test/inventory-secrets.test.js | the program is a name on PATH or an absolute path | `replay` (3 inventories) |
| test/inventory-secrets.test.js | a name that no target or reviewer uses is refused | `replay` (1 inventories) |
| test/inventory-secrets.test.js | credentialVariables lists the reviewer keys, then the variables of the kinds | `replay` (2 inventories) |
| test/inventory-targets.test.js | the sample of every kind gives the same inventory in both forms | `replay` (28 inventories) |
| test/inventory-targets.test.js | a file with every kind and all the settings gives the same inventory in both forms, its routes and their files too | `replay` (6 inventories) |
| test/inventory-targets.test.js | the order of the keys in the file plays no part, and the file that was read is not changed | `replay` (2 inventories) |
| test/inventory-targets.test.js | a mistake in an entry or in a setting has the same text in both forms | `replay` (14 inventories) |
| test/inventory-targets.test.js | every refusal about "targets", word for word | `replay` (142 inventories) |
| test/inventory-targets.test.js | a file with several mistakes is refused for the first of them in a fixed order | `replay` (17 inventories) |
| test/inventory-targets.test.js | odd JSON: rawItems gives the items of its places and never throws, and validateInventory refuses it clearly | `replay` (30 inventories) |
| test/inventory-targets.test.js | for a valid file both ways of rawItems give the same items: every way those of the targets, and the first those of the port forwards too | `replay` (6 inventories) |
| test/inventory-targets.test.js | a file with a key written twice is refused with the key and its place, in both forms | `replay` (65 inventories) |
| test/inventory-targets.test.js | the samples and the examples of the pages have no key twice | `replay` (33 inventories) |
| test/inventory-targets.test.js | every file that another project names is kept from local targets: older form, new form, and a file that mixes them | `replay` (4 inventories) |
| test/inventory-targets.test.js | ksproxy check refuses a local folder that holds one file that another project names, each file alone, in each form | `replay` (45 inventories) |
| test/inventory-targets.test.js | the files and the ports of a project that misspells "targets" are kept all the same | `replay` (1 inventories) |
| test/inventory-targets.test.js | another project whose file has a key twice lets no local target open, in both forms, and the refusal says why | `replay` (1 inventories) |
| test/inventory-targets.test.js | another project whose file has a key twice: no cluster opens, its variables are not named, and the files after it are still read | `worlds` (`tests/worlds.rs`); the start of a cluster is of the part start: the node rust-node-app |
| test/inventory-targets.test.js | start skips and doctor fails a local target whose folder holds a file named under "targets" of another project | `worlds` (`tests/worlds.rs`) for the files; the start and doctor: the node rust-node-app |
| test/inventory-targets.test.js | the ports that another project names count as used in the new form and in a file that mixes the forms | `replay` (1 inventories) |
| test/inventory-targets.test.js | everyCredential names the variables of another project in both forms; a file that is not valid names none, as before | `worlds` (`tests/worlds.rs`) |
| test/inventory-targets.test.js | everyCredential names the variables of a project whose rule has a group with the flag i, on every Node.js | not ported: `withCaseGroups` is not needed with the engine here (DIFFERENCES.md) |
| test/inventory-targets.test.js | a command of "secrets" gets no credential variable of another project whose file has the new form | `worlds` (`tests/worlds.rs`); the running of the command: `start/tests/said_sources.rs`, `a_command_of_one_project_does_not_get_the_credential_variables_of_another` |
| test/inventory-targets.test.js | the page reads a valid file in the new form as one in the older form, and the entries of a file that is not valid in each form | the page is of the part web: the node rust-node-app |
| test/inventory-targets.test.js | the page says why a file with a key twice is refused and shows the entries that are left of it, and none of another object than "targets" | the page is of the part web: the node rust-node-app |
| test/inventory-targets.test.js | ksproxy init writes the kinds under "targets", and check, list, start and doctor work on that file | `replay` (2 inventories) |
| test/jumps-inventory.test.js | a target without jumps has no jumps key | `replay` (1 inventories) |
| test/jumps-inventory.test.js | one jump is kept, and extra spaces are normalised | `replay` (1 inventories) |
| test/jumps-inventory.test.js | several jumps with every supported option are kept in order | `replay` (1 inventories) |
| test/jumps-inventory.test.js | every error names the entry and the field | `replay` (6 inventories) |
| test/jumps-inventory.test.js | an entry that is not a plain command is refused with the tokenizer message | `replay` (3 inventories) |
| test/jumps-inventory.test.js | an entry must start with ssh | `replay` (2 inventories) |
| test/jumps-inventory.test.js | an unsupported or glued option is named and the supported ones are listed | `replay` (4 inventories) |
| test/jumps-inventory.test.js | an option needs a value that does not start with "-" | `replay` (3 inventories) |
| test/jumps-inventory.test.js | exactly one server must follow the options | `replay` (4 inventories) |
| test/jumps-inventory.test.js | the server must pass the host check | `replay` (2 inventories) |
| test/jumps-inventory.test.js | a word that starts with "=" is refused | `replay` (4 inventories) |
| test/jumps-inventory.test.js | an entry that is not a command says what is expected | `replay` (6 inventories) |
| test/jumps-inventory.test.js | a "~" is refused and the reason is given | `replay` (1 inventories) |
| test/jumps-inventory.test.js | an option that is not a listed setting is refused | `replay` (3 inventories) |
| test/jumps-inventory.test.js | "any" together with jumps is an inventory error, and "any" without jumps is not | `replay` (2 inventories) |
| test/jumps-inventory.test.js | jumps is an unknown key on local and cluster targets | `replay` (2 inventories) |
| test/jumps-inventory.test.js | a target with jumps may still use review | `replay` (1 inventories) |
| test/jumps-inventory.test.js | a jump with a hop that starts with "-" is refused with the full text the owner sees | `replay` (2 inventories) |
| test/protect-inventory.test.js | a local target without protect has no protect key | `replay` (1 inventories) |
| test/protect-inventory.test.js | protect entries are cleaned and kept in order | `replay` (1 inventories) |
| test/protect-inventory.test.js | protect must be a list of 1 to 50 entries | `replay` (5 inventories) |
| test/protect-inventory.test.js | each entry is a path of 1 to 512 bytes without control characters | `replay` (6 inventories) |
| test/protect-inventory.test.js | an entry is relative to the folder and stays inside it | `replay` (7 inventories) |
| test/protect-inventory.test.js | an entry may not be listed twice, also in another spelling | `replay` (1 inventories) |
| test/protect-inventory.test.js | protect is an unknown key on the other kinds of target | `replay` (1 inventories) |
| test/trust-inventory.test.js | an inventory without extraCaFiles has none | `replay` (2 inventories) |
| test/trust-inventory.test.js | extraCaFiles gives each path as written and as the absolute, normalised path of the file | `replay` (1 inventories) |
| test/trust-inventory.test.js | extraCaFiles that is not a list, or an empty list, is refused | `replay` (6 inventories) |
| test/trust-inventory.test.js | an entry of extraCaFiles that is not a non-empty absolute or ~/ path is refused with its position | `replay` (9 inventories) |
| test/trust-inventory.test.js | two entries of extraCaFiles that name the same file are refused | `replay` (3 inventories) |
| test/trust-inventory.test.js | loadInventory reads extraCaFiles from the file | `replay` (1 inventories), `inventory::tests::only_a_regular_file_of_at_most_4_mib_is_read` |
| test/tunnel-inventory.test.js | the stand-in kind meets the contract | `replay` (1 inventories) |
| test/tunnel-inventory.test.js | a kind with tunnelTo: tunnel is taken off before validate and kept beside the target | `replay` (2 inventories) |
| test/tunnel-inventory.test.js | a route without jumps, a route with spaces in a jump, and a route with maxOutputKiB | `replay` (1 inventories) |
| test/tunnel-inventory.test.js | a route cannot be changed after it was validated | `replay` (1 inventories); a copy or a change: the type does not allow it |
| test/tunnel-inventory.test.js | tunnelRoute refuses an object that validateInventory did not give, a copy of one included | `replay` (2 inventories); a copy or a change: the type does not allow it |
| test/tunnel-inventory.test.js | every refusal of a route on a kind with tunnelTo, with its exact text | `replay` (10 inventories) |
| test/tunnel-inventory.test.js | tunnelProblem: a text it gives is an inventory error for that target | `replay` (2 inventories) |
| test/tunnel-inventory.test.js | a kind with tunnelTo and no tunnelProblem takes a route | `replay` (1 inventories) |
| test/tunnel-inventory.test.js | the other checks come in their order: maxOutputKiB, then the route, then the kind, then tunnelProblem | `replay` (3 inventories) |
| test/tunnel-inventory.test.js | a brokered kind without tunnelTo: tunnel is refused, for every such kind of this step | `replay` (7 inventories) |
| test/tunnel-inventory.test.js | http, elasticsearch and rabbitmq take a route: the target is the same as without it, and the route is beside it | `replay` (9 inventories) |
| test/tunnel-inventory.test.js | ssh and local refuse tunnel as an unknown key, as before; kubernetes keeps its own tunnel | `replay` (4 inventories) |
| test/tunnel-inventory.test.js | no copy, text or listing of the inventory or of its targets holds the route | `replay` (1 inventories); `inventory::tests::the_debug_text_holds_nothing_of_the_file` |
| test/tunnel-inventory.test.js | a session of a target with a route: session.json, AGENT.md, list_targets and the session files hold none of it | the session is of the part start: the node rust-node-app |
| test/tunnel-inventory.test.js | a service tunnel jump with a hop that starts with "-" is refused with the full text the owner sees | `replay` (2 inventories) |
| test/review-inventory.test.js | no reviewers block gives an empty reviewers object and no review on targets | `replay` (1 inventories) |
| test/review-inventory.test.js | a reviewer gets defaults and a trailing slash | `replay` (1 inventories) |
| test/review-inventory.test.js | explicit timeoutSeconds and maxCalls are kept | `replay` (1 inventories) |
| test/review-inventory.test.js | a review on an ssh and a kubernetes target is kept, accept defaults to sure | `replay` (1 inventories) |
| test/review-inventory.test.js | reviewer fields are validated | `replay` (16 inventories) |
| test/review-inventory.test.js | keyEnv may not name a variable the session needs | `replay` (27 inventories) |
| test/review-inventory.test.js | http is accepted for any host: for the three local hosts and for another host | `replay` (5 inventories) |
| test/review-inventory.test.js | review fields are validated | `replay` (11 inventories) |
| test/review-inventory.test.js | a local review needs a list of programs, and only a local review may have one | `replay` (12 inventories) |
| test/local-inventory.test.js | the sample local rules are useful under the flag-free wildcard rule | the rules of the sample of local: the node rust-node-kinds |
| test/local-inventory.test.js | the sample inventory carries one local target and it is normalised | `replay` (1 inventories) |
| test/local-inventory.test.js | defaults: allow and description | `replay` (1 inventories) |
| test/local-inventory.test.js | an empty inventory has an empty local list, and the folder is tidied | `replay` (3 inventories) |
| test/local-inventory.test.js | allowOutsidePaths is no longer accepted, with any value: it is an unknown key like a typo | `replay` (5 inventories) |
| test/local-inventory.test.js | cwd is required, absolute or ~/ | `replay` (4 inventories) |
| test/local-inventory.test.js | allow "any" is an inventory error for a local target | `replay` (1 inventories) |
| test/local-inventory.test.js | allow must be an array of valid rules | `replay` (3 inventories) |
| test/local-inventory.test.js | unknown keys and a bad description are errors | `replay` (3 inventories) |
| test/local-inventory.test.js | names follow the same rules, are unique within local and across kinds | `replay` (6 inventories) |
| test/local-inventory.test.js | every local rule must start with the program name: not "*", not "..." | `replay` (5 inventories) |
| test/local-inventory.test.js | the program-name rule is for local targets only | `replay` (2 inventories) |
| test/e2e-inventory.test.js | the e2e inventory loads, at the top level and under "targets" | `replay` (2 inventories) |
| test/e2e-inventory.test.js | the projects of the e2e driver load | `replay` (2 inventories) |
| test/e2e-inventory.test.js | the ssh targets with a saved password: the login, the ProxyJump and the variable | `replay` (1 inventories) |
| test/e2e-inventory.test.js | every password variable of the e2e servers is given by the driver, and its value is made and listed as a secret | `replay` (2 inventories) |
| test/e2e-inventory.test.js | the validator refuses what the e2e check is there to catch: a bad passwordEnv, a lax host key check, and passwordEnv on another kind | `replay` (4 inventories) |
| test/e2e-inventory.test.js | e2e inventory of group ${name}: ksproxy's own loader accepts it | the drivers of `scripts/e2e.sh`, which run against the program: the node rust-node-app |
| test/e2e-inventory.test.js | e2e inventory: every kind of the inventory belongs to a group | the drivers of `scripts/e2e.sh`, which run against the program: the node rust-node-app |
| test/e2e-inventory.test.js | e2e inventory: the new http and mcp targets stand under their own kinds | the drivers of `scripts/e2e.sh`, which run against the program: the node rust-node-app |
| test/e2e-inventory.test.js | e2e drivers: no two Grafana searches use the same words, so the log of the stand-in tells the targets apart | the drivers of `scripts/e2e.sh`, which run against the program: the node rust-node-app |
| test/identity-file-protect.test.js | secretFiles of the ssh and Kubernetes kinds give the key files; routeKeyFiles gives those of the service tunnels | `replay` (1 inventories) |
| test/identity-file-protect.test.js | knownHostsFiles: the absolute UserKnownHostsFile of options, ~/ expanded, never one with % or a relative one | `ksp_base::checks::known_hosts_files`, tested in ksp-base |
| test/identity-file-protect.test.js | the UserKnownHostsFile of options is kept from local targets in the four places | `replay` (1 inventories) |
| test/identity-file-protect.test.js | UserKnownHostsFile=/dev/null breaks nothing: the ssh target and a local target both open | opening targets is of the part start: the node rust-node-app |
| test/identity-file-protect.test.js | otherSecretFiles takes identityFile of ssh entries and tunnel.identityFile of every kind in the other files | `worlds` (`tests/worlds.rs`) |
| test/identity-file-protect.test.js | ksproxy check refuses a local folder that holds the key of an ssh target, a Kubernetes tunnel, a service tunnel, or another file | `worlds` (`tests/worlds.rs`) for the files; `ksproxy check`: the node rust-node-app |
| test/identity-file-protect.test.js | start skips and doctor fails a local target whose folder holds the key, with the text of a kubeconfig | `worlds` (`tests/worlds.rs`) for the files; the start and doctor: the node rust-node-app |
| the tests of the kinds that also call validateInventory | their inventories | recorded with the others where the file names `src/inventory.js`; the tests of a kind: the node rust-node-kinds |
| new | the address of a reviewer is kept as Node reads it | `inventory::tests::the_address_of_a_reviewer_is_kept_as_node_reads_it` |

## projects

What only reads the folders is `ksp_base::projects`. `worlds` is `tests/worlds.rs`: the files and live sessions of several projects, made at random (`tests/cases/world.mjs`), against what Node answers for every function here; 600 are kept and run, 32,000 were compared.

| JavaScript | Test | Rust |
| --- | --- | --- |
| test/projects-ports.test.js | two projects whose files name the same proxyPort, started at the same moment: neither opens the cluster | `worlds` (`tests/worlds.rs`); the start: the node rust-node-app |
| test/projects-ports.test.js | after the proxy of a running project died, another project with that port is refused, by the file and by the live session | `worlds` (`tests/worlds.rs`); the start: the node rust-node-app |
| test/projects-ports.test.js | a tunnel.localPort named in another file is refused the same way, in both directions; a free cluster opens | `worlds` (`tests/worlds.rs`); the start: the node rust-node-app |
| test/projects-ports.test.js | another inventory file that cannot be read or is not JSON refuses every cluster of this start; the other targets open | `worlds` (`tests/worlds.rs`); the start: the node rust-node-app |
| test/projects-ports.test.js | another inventory file that is a named pipe, a device or over 4 MiB is refused at once, and the refusals say why | `projects::tests::a_pipe_a_device_or_a_file_over_4_mib_is_refused_and_the_refusals_say_why` |
| test/projects-ports.test.js | a default user with one inventory file opens the cluster as before: no projects folder, no other session | `worlds` (`tests/worlds.rs`); the start: the node rust-node-app |
| test/projects-ports.test.js | otherInventories reads every other file as JSON, skips its own and the missing ones, and stops at the first it cannot read | `worlds` (`tests/worlds.rs`), `projects::tests::a_projects_folder_that_cannot_be_listed_stops_the_reading` |
| test/projects-ports.test.js | usedPorts takes the integer ports of the kind from every other file and every other live session, the first place wins | `worlds` (`tests/worlds.rs`) |
| test/projects-ports.test.js | usedPorts takes the integer ports of the port forwards of another live session too; portTaken says them, and every port while a file cannot be read | `worlds` (`tests/worlds.rs`) |
| test/projects-ports.test.js | projectNames gives the default first when inventory.json exists, then the project files by name, whatever the project of the env | `ksp_base::projects`, tested in ksp-base |
| test/projects-ports.test.js | projectNames with no project file, or with a projects folder that cannot be read | `ksp_base::projects`, tested in ksp-base |
| test/projects-ports.test.js | isProjectFolder is true for the default and for a project that has a folder of its own, as liveSessions finds it | `ksp_base::projects`, tested in ksp-base |
| test/projects-ports.test.js | init picks for the cluster sample the first ports from its own upward that no other file or live session uses | `worlds` (`tests/worlds.rs`) for the used ports, `replay::the_sample_of_init_is_that_of_node`; `ksproxy init`: the node rust-node-app |
| test/projects-ports.test.js | without other files init writes the sample ports as before | `replay::the_sample_of_init_is_that_of_node`; `ksproxy init`: the node rust-node-app |
| test/projects-secrets.test.js | a local target never opens on a folder that holds a file another inventory file names, and check says the same | `worlds` (`tests/worlds.rs`) for the files; the start: the node rust-node-app |
| test/projects-secrets.test.js | the session of a local target records the files that every inventory file names, so a call can never reach them | `worlds` (`tests/worlds.rs`) for the files; the session: the node rust-node-app |
| test/projects-secrets.test.js | another inventory file that cannot be read or is not JSON skips every local target of this start; check refuses the same way | `worlds` (`tests/worlds.rs`) for the problem; the start: the node rust-node-app |
| test/projects-secrets.test.js | otherSecretFiles keeps what secretFiles of each kind gives for the other files, as absolute paths | `worlds` (`tests/worlds.rs`) |
| test/projects-secrets.test.js | a secret file named only in projects/default.json is in everySecretFile, for the default and for a project | `worlds` (`tests/worlds.rs`), `projects::tests::a_secret_file_of_projects_default_json_is_kept_from_every_command` |
| test/projects-secrets.test.js | the extra CA files of this inventory and of every other file are among the files that no local target may reach | `worlds` (`tests/worlds.rs`) |
| test/projects-secrets.test.js | ksproxy check refuses a local folder that holds an extra CA file of this inventory or of another one | `worlds` (`tests/worlds.rs`) for the files; `ksproxy check`: the node rust-node-app |
| test/portforward-projects.test.js | the files of the new servers and clusters of the port forwards of every other file are kept from local targets, used or not, also where the file is not valid | `worlds` (`tests/worlds.rs`) |
| test/portforward-projects.test.js | the localPort and the tunnel port of the port forwards of another file are used ports (those of a live session: test/projects-ports.test.js) | `worlds` (`tests/worlds.rs`) |
| test/portforward-projects.test.js | ksproxy check warns about each port forward that no target uses and that has no localPort, and decides as before | `replay` (the warnings of the section); `ksproxy check`: the node rust-node-app |
| new | a file with a reviewer names the variables that hold its secrets | `projects::tests::a_file_with_a_reviewer_names_its_variables` |

## inventory-access

`access` is `tests/access.rs`, with the stand-in file system of the JavaScript (`tests/common/standin.rs`) and with real files. Beside it `tests/access_random.rs`: made-up file systems and folders of this machine against Node (240,000 and 24,000 were compared, 4,000 and 800 are kept).

| JavaScript | Test | Rust |
| --- | --- | --- |
| test/inventory-access.test.js | a file in your own home is fine, though you can change it | `access::your_own_file_and_a_file_of_root_are_fine` |
| test/inventory-access.test.js | a file and folders of root that others cannot write are fine | `access::your_own_file_and_a_file_of_root_are_fine` |
| test/inventory-access.test.js | a file that is not there is left out, as is a path under a file | `access::your_own_file_and_a_file_of_root_are_fine` |
| test/inventory-access.test.js | a file that the group or others can write fails, with the fix | `access::a_file_that_the_group_or_others_can_write_fails_with_the_fix` |
| test/inventory-access.test.js | a folder above the file that the group or others can write fails, whoever owns it, and a root folder asks for sudo | `access::the_folders_above_are_checked_and_a_folder_of_root_asks_for_sudo` |
| test/inventory-access.test.js | a node of another user fails: owner, and the fix is chown; both reasons come with both fixes | `access::the_folders_above_are_checked_and_a_folder_of_root_asks_for_sudo` |
| test/inventory-access.test.js | a folder that others can write passes only when root owns it and it has the sticky bit | `access::only_a_sticky_folder_of_root_may_be_written_by_others` |
| test/inventory-access.test.js | the sticky exemption is for folders: a file with the bit is not exempt, nor a root folder without it | `access::only_a_sticky_folder_of_root_may_be_written_by_others` |
| test/inventory-access.test.js | a link in the path: its target is checked as the real path, and the link itself by its owner | `access::a_link_is_checked_by_its_owner_and_its_target_as_the_real_path` |
| test/inventory-access.test.js | a chain of links: the folder of each link on the way is checked, and a link that cannot be read fails | `access::each_link_of_a_chain_is_checked_and_a_link_that_cannot_be_read_fails` |
| test/inventory-access.test.js | the inventory file itself a link: its owner counts, and its target is checked | `access::the_file_itself_may_be_a_link` |
| test/inventory-access.test.js | as root, a node of another user is refused with no chown fix | `access::as_root_there_is_no_chown_fix_and_a_file_of_root_is_fine_for_root` |
| test/inventory-access.test.js | a link to a folder of another user is checked at its real path, and named as the path as given first | `access::a_link_to_a_folder_of_another_user_is_named_as_given_first` |
| test/inventory-access.test.js | a file named twice, or two files in one folder, name the failing folder once | `access::a_failing_folder_is_named_once_and_a_path_that_cannot_be_checked_says_its_code` |
| test/inventory-access.test.js | a path that cannot be checked fails with its code: realpath, lstat, and an error with no code | `access::a_failing_folder_is_named_once_and_a_path_that_cannot_be_checked_says_its_code` |
| test/inventory-access.test.js | no user id, as on Windows: nothing is checked | `access::without_a_user_id_nothing_is_checked` |
| test/inventory-access.test.js | ownUid is the id of the process, or null without getuid | `access::without_a_user_id_nothing_is_checked` |
| test/inventory-access.test.js | the refusal: a line that says why, then one line for each file or folder; or all as one line | `access::the_refusal_says_why_then_one_line_for_each` |
| test/inventory-access.test.js | a path with a quote is quoted for the fix | `access::a_path_with_a_quote_is_quoted_for_the_fix` |
| test/inventory-access.test.js | real files: a file only you can write is fine; one that others can write is refused with its path | `access::real_files_one_that_only_you_can_write_and_one_that_others_can` |
| test/inventory-access.test.js | init that cannot write: a folder of root needs sudo, and the text never advises sudo ksproxy | `access::a_write_that_is_not_allowed_says_who_may` |
| test/inventory-access.test.js | init that cannot write: a folder of another user, a folder that cannot be read at all, and an error that is not a refusal | `access::a_write_that_is_not_allowed_says_who_may` |
| test/inventory-access.test.js | a group-writable node of yours passes only when its group is your private group | `access::a_group_writable_node_passes_only_when_its_group_is_your_private_group` |
| test/inventory-access.test.js | on macOS the group staff lists root and every user: a group-writable file is refused | `access::a_private_group_needs_one_line_of_its_gid_local_sources_and_plain_numbers` |
| test/inventory-access.test.js | ownGid is the group id of the process, or null without getgid | `access::without_a_user_id_nothing_is_checked` |
| test/inventory-access.test.js | root runs ksproxy on a file of root: no problem | `access::as_root_there_is_no_chown_fix_and_a_file_of_root_is_fine_for_root` |
| test/inventory-access.test.js | the files that inventories name: extra CA files and known hosts files, never key files | `access::the_files_that_inventories_name_are_checked_and_never_key_files` |
| test/inventory-access.test.js | the private group needs one line of its gid, local sources only and plain numbers | `access::a_private_group_needs_one_line_of_its_gid_local_sources_and_plain_numbers` |
| test/inventory-access.test.js | a private group with others writing too: only the others are named; a file of root with group 0 is not exempt | `access::only_a_sticky_folder_of_root_may_be_written_by_others` |
| test/inventory-access.test.js | a file that the inventory names and that is not there yet: its nearest folder is held to the rule, with no sticky exemption | `access::a_named_file_that_is_not_there_holds_its_nearest_folder_to_the_rule` |
| test/inventory-access.test.js | the nearest folder of a missing file is the root when nothing above it is there | `access::a_named_file_that_is_not_there_holds_its_nearest_folder_to_the_rule` |
| test/inventory-access.test.js | the known hosts files of the routes of a real inventory are named too | `access::the_files_that_inventories_name_are_checked_and_never_key_files` |
| test/inventory-access.test.js | nothing there at all, not even the root: the root is the folder that cannot be checked | `access::a_named_file_that_is_not_there_holds_its_nearest_folder_to_the_rule` |
| test/inventory-access.test.js | the links of macOS: an inventory in /tmp or in /var/folders passes, since /private/tmp is a sticky folder of root above it | `access::the_links_of_macos_pass_and_a_link_that_is_the_file_is_checked_strictly` |
| test/inventory-access.test.js | a link that is the inventory file itself has its target checked strictly: a sticky folder of root is no file | `access::the_links_of_macos_pass_and_a_link_that_is_the_file_is_checked_strictly` |
| test/inventory-access.test.js | a link to a folder that others can write and that has no sticky bit is still refused | `access::the_links_of_macos_pass_and_a_link_that_is_the_file_is_checked_strictly` |
| test/inventory-access.test.js | a file named in the inventory and not there yet, on the layout of macOS: /tmp is refused with the note, a folder of yours is fine | `access::the_links_of_macos_pass_and_a_link_that_is_the_file_is_checked_strictly` |
| test/inventory-access-run.test.js | start refuses a config folder that others can write: the folder, why and the fix, code 1, nothing opened | a run of start, doctor, init, portforward, secrets or reconnect: the node rust-node-app |
| test/inventory-access-run.test.js | a start that is not refused says the one WARN line, since the owner of the files can change them | a run of start, doctor, init, portforward, secrets or reconnect: the node rust-node-app |
| test/inventory-access-run.test.js | --all-projects checks every project file first and refuses the whole start, naming each bad file once | a run of start, doctor, init, portforward, secrets or reconnect: the node rust-node-app |
| test/inventory-access-run.test.js | start with a list of projects and with every project refuses the same way | a run of start, doctor, init, portforward, secrets or reconnect: the node rust-node-app |
| test/inventory-access-run.test.js | start with one project refuses a project file that others can write | a run of start, doctor, init, portforward, secrets or reconnect: the node rust-node-app |
| test/inventory-access-run.test.js | doctor says a FAIL line with the same text, opens no target, and gives 1 | a run of start, doctor, init, portforward, secrets or reconnect: the node rust-node-app |
| test/inventory-access-run.test.js | doctor says the one WARN line when the owner can change the files, once for every project | a run of start, doctor, init, portforward, secrets or reconnect: the node rust-node-app |
| test/inventory-access-run.test.js | portforward refuses before it reads an inventory or asks anything | a run of start, doctor, init, portforward, secrets or reconnect: the node rust-node-app |
| test/inventory-access-run.test.js | init makes a private folder and file, leaves a folder that is there as it is, and says which file it could not write | a run of start, doctor, init, portforward, secrets or reconnect: the node rust-node-app |
| test/inventory-access-run.test.js | init in a folder of root says that it needs sudo, and never advises sudo ksproxy | a run of start, doctor, init, portforward, secrets or reconnect: the node rust-node-app |
| test/inventory-access-run.test.js | a known hosts file that others can write refuses start, doctor and a start of projects, before anything opens | a run of start, doctor, init, portforward, secrets or reconnect: the node rust-node-app |
| test/inventory-access-run.test.js | the same files that nobody else can write refuse nothing | a run of start, doctor, init, portforward, secrets or reconnect: the node rust-node-app |
| test/inventory-access-run.test.js | secrets and reconnect refuse an unsafe inventory with the same text, and list, check and mcp-template do not | a run of start, doctor, init, portforward, secrets or reconnect: the node rust-node-app |
| review | the real path as `fs.realpathSync` of Node gives it | `access::the_real_path_is_the_one_that_node_gives` |
| new | the known hosts files of the routes are named files | `access::the_known_hosts_files_of_the_routes_of_port_forwards_are_named_files` |
| new | a named file that is not there, in a folder that others can write | `access::a_named_file_that_is_not_there_is_refused_for_a_folder_that_others_can_write` |
| new | a gid of other signs; brackets in nsswitch.conf | `access::a_gid_of_other_signs_is_no_gid_and_brackets_part_two_sources` |
| new | the folder that stands in cannot be resolved; the walk ends | `access::a_folder_that_stands_in_and_cannot_be_resolved_is_not_walked`, `a_node_is_walked_once_so_that_the_walk_ends` |

## doctor-folder

| JavaScript | Test | Rust |
| --- | --- | --- |
| test/doctor-leftovers.test.js | a doctor killed with SIGKILL leaves its short folder, its proxy and its ssh master: the next doctor stops them and removes the folder | `doctor_folder::tests::a_folder_has_six_random_signs_mode_0700_and_the_record_of_its_owner`; the run of doctor and its clean-up by the real kinds: the node rust-node-app |
| test/doctor-leftovers.test.js | the next doctor stops what a killed doctor of an older version left, with the line of its own clean-up | a run of doctor: the node rust-node-app |
| test/doctor-leftovers.test.js | the next start stops what a killed doctor of an older version left, one without a list of its programs, with the line of its own clean-up, removes the folder, and opens the cluster on that port | a run of start: the node rust-node-app |
| test/doctor-leftovers.test.js | a doctor folder is cleaned only when its owner record names a process that is gone, and a folder that resists is left | `doctor_folder::tests::a_folder_is_cleaned_only_when_its_owner_is_gone_and_a_folder_that_resists_is_left` |
| test/doctor-leftovers.test.js | two clean-ups at once, as the starts of several projects run them: the first takes the folder over, the second leaves it | `doctor_folder::tests::two_clean_ups_at_once_and_no_root_folder` |
| test/doctor-leftovers.test.js | the clean-up of leftovers leaves the folder vault of the store and its files alone | `doctor_folder::tests::the_folder_of_the_secret_store_is_left_alone` |
| review | two clean-ups on threads of one process take each folder once | `doctor_folder::tests::clean_ups_on_several_threads_take_each_folder_once` |
| review | a record that only Node can read, and a young folder without a record, are left | `doctor_folder::tests::a_record_that_only_node_can_read_and_a_young_folder_are_left` |
| new | a removal that fails leaves the record (as an ordinary user; as root only the refusal of `remove`) | `doctor_folder::tests::a_removal_that_fails_leaves_the_record_and_what_comes_after` |

## 0.29.0: the kinds of the owner, a key written twice

`own::` is `tests/own.rs`.

| JavaScript | Test | Rust |
| --- | --- | --- |
| test/own-kinds-inventory.test.js | an inventory with a kind of its own loads, with its targets under "targets" or at the top level | `own::an_inventory_with_a_kind_of_its_own_loads_in_both_forms`, `replay` |
| test/own-kinds-inventory.test.js | "kinds" and each of its entries must be objects | `own::kinds_and_each_entry_must_be_objects_and_a_mistake_names_the_kind` |
| test/own-kinds-inventory.test.js | a mistake in a definition names the kind, also when it has no target | `own::kinds_and_each_entry_…`, `replay`; the texts are those of `base::own::checked_kind` |
| test/own-kinds-inventory.test.js | a name that ksproxy uses, or of another form, is no name of a kind | `base::own` (the trunk), `replay` |
| test/own-kinds-inventory.test.js | a label of ksproxy is refused, written or by default | `base::own` (the trunk), `replay` |
| test/own-kinds-inventory.test.js | "kinds" in "targets", a list without its kind, a kind at both places and a name used twice are refused | `own::kinds_in_targets_a_list_without_its_kind_and_a_name_twice_are_refused` |
| test/own-kinds-inventory.test.js | a key written twice in "kinds" is refused | `own::a_key_written_twice_in_any_object_is_refused` |
| test/own-kinds-inventory.test.js | a target of an own kind takes no tunnel and no portforward | `own::a_target_of_an_own_kind_takes_no_tunnel_and_no_portforward` |
| test/own-kinds-inventory.test.js | every source of env works on an own kind, and its variables are those of the credentials | `own::every_source_of_env_gives_the_variables_of_an_own_kind`, `replay`; the sources of env are read by the command kind |
| test/own-kinds-inventory.test.js | the picker shows a group for an own kind, --all takes it, and there is no flag for it | of the part start |
| test/own-kinds-inventory.test.js | check, list, validate and doctor work with the own kind of the inventory | of the part commands |
| test/own-kinds-inventory.test.js | list of an own kind leaves out a project without it, and says when a project has none of its targets | of the part commands |
| test/own-kinds-inventory.test.js | check with no inventory file, or one that does not load, keeps to the usage or says why | of the part commands |
| test/own-kinds-inventory.test.js | start of another target runs in a project with own kinds, and portforward opens its ports there | of the parts start and commands |
| test/inventory-repeated-key.test.js | a key written twice in any object of the file is refused with the key and the place of the second | `own::a_key_written_twice_in_any_object_is_refused`, `replay` |
| test/inventory-repeated-key.test.js | the same key in two objects, and in a list of objects, is no key written twice | `base::json_place::repeated_key_looks_at_every_object`, `replay` |
| test/inventory-repeated-key.test.js | the commands say so, for the file of their project and for that of another one | `worlds` for the file of another project; the commands are of the part commands |
| test/inventory-terminal.test.js | An inventory error is cleaned for the terminal before it is printed | `own::an_inventory_error_is_cleaned_for_the_terminal`; the commands are of the part commands |
| src/portforward.js | oracle, cassandra and mssql take host and port from "to" | `own::the_kinds_of_0_29_0_take_their_address_from_a_portforward` |

## Lines without a test

2,386 lines; 11 are not run by the tests when they run as root (`llvm-cov`, as INTERFACES.md says).

| Where | Lines | Why |
| --- | --- | --- |
| `inventory_access.rs`, `realpath` | 4 | the bound of the walk of links, so that it ends |
| `inventory_access.rs`, `inspect_files` | 3 | a relative path while the folder that the program runs in is gone |
| `portforward.rs`, `check_section` | 1 | `check_common` has refused what is no object; the types need the branch |
| `select.rs`, `wait_for_input` | 1 | the closing brace of the `if`, which llvm-cov counts apart; the signal itself is tested |
| `select.rs`, `checkbox` | 2 | the end of a future that never ends |

## Not covered here

| What | Where it is checked |
| --- | --- |
| The rules that each kind has for its own entry, `ports`, `secrets`, `secretFiles` | the tests of the kinds; here the stand-ins give back what the kinds of Node answered: the node rust-node-kinds |
| The runs of start, doctor, check, init, portforward and the web page | the node rust-node-app |
| macOS | the `rust-mac-*` runs, which the main session starts |
