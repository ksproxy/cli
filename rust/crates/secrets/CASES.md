# The cases of the JavaScript tests of the part secrets

A test is named by its module and function, `vault::a_round_trip` being `src/vault/tests.rs`. What Rust's types rule out (a key that is no buffer, a name that is a number) has no test of its own.

**Against Node, by random input:** `tests/cases/vault.mjs` writes entries with src/vault.js, and changed, cut, swapped and handmade files, from raw text, with what Node answers; `vault::random_files_open_and_are_refused_as_in_node` reads them, and seals each again with the nonce of Node, which must give Node's text byte for byte: so each side opens what the other wrote. A second argument of the script makes a larger file that is not kept (`KSPROXY_VAULT_CASES`).

`tests/cases/vault_access.mjs` does the same for key.json: stores that Node made with a passphrase, and 4,000 changed records from raw text (`vault_access::a_key_file_is_taken_or_refused_as_in_node`).

**Node and Rust as two processes on one store,** in turn and at the same moment, with a new key in the middle: `tests/both.rs`. It needs Node and runs only when asked (`KSPROXY_NODE=... cargo test -p ksp-secrets --test both -- --ignored`).

The keychain programs of the tests are `tests/cases/fake-*.sh`, as those of test/fixtures/; no test reaches a real keychain.

**Lines without a test,** each an answer to a failure that a test cannot make: the random source of the system fails (`vault::seal`, `vault_access`: the store is not made); an HMAC refuses a key (`vault::hmac`: it takes any); scrypt or its thread fails (`vault_access::derive`: the store is locked); the system refuses a signal handler, and a signal interrupts `poll` (`terminal/own.rs`). The report of llvm-cov counts the closures among them, which stand in lines that do run.

**What no test holds,** as it would hang on a moment: that the thread that reads the terminal is waited for before raw mode goes off (`terminal/own.rs`; without that it could be in a read that then takes a line of the shell). As root only: `secret_file::a_folder_of_another_user_is_refused`. That kubectl has its 30 seconds is held by the constant and by a shorter limit (`secret_file::what_kubectl_printed_is_never_passed_on`).

## test/vault.test.js

The recorded answers of src/vault.js: `vault::the_recorded_answers`.

| Case | Covered by |
| --- | --- |
| vaultDir is the folder vault of the root state folder, for every project | `vault::the_folder_is_the_same_for_every_project` |
| a round trip: write, read, replace, another name, remove | `vault::a_round_trip` |
| a value is any JSON value: a login keeps its object | `vault::a_value_is_any_json_value` |
| no value or name in the clear on disk | `vault::no_value_or_name_in_the_clear_on_disk` |
| the file name is the HMAC of type and name, with a key derived from the store key | `vault::the_recorded_answers`, `vault::random_files_open_and_are_refused_as_in_node` |
| a file holds exactly format, file, nonce, data and tag, and every write has a fresh nonce | `vault::a_file_holds_its_five_fields_and_a_fresh_nonce` |
| seal and unseal: the header is authenticated and every problem is a VaultError | `vault::seal_and_unseal` |
| a damaged file: (20 cases) | `vault::a_damaged_file` |
| a file of exactly 1 MiB is still read | `vault::a_file_of_exactly_1_mib_is_still_read` |
| listItems sorts by type then name and ignores every other file | `vault::the_list_is_sorted_and_ignores_every_other_file` |
| a link to nothing in place of a file counts as no file | `vault::a_link_to_nothing_counts_as_no_file` |
| listItems of a missing folder is empty and makes nothing; a file in place of the folder throws | `vault::a_missing_folder_and_a_file_in_its_place` |
| a file is bound to exactly the type and name asked for | `vault::a_file_is_bound_to_exactly_its_type_and_name` |
| the reviewer probe: a type with a line end does not answer for another pair | `vault::a_file_is_bound_to_exactly_its_type_and_name`, `vault::another_type_is_refused_and_listed_as_damaged` |
| a type other than secret or login is refused, and listed as damaged | `vault::another_type_is_refused_and_listed_as_damaged` |
| every function that takes the key refuses one that is not a Buffer of 32 bytes | `vault::every_function_refuses_a_key_of_another_length` |
| a folder at the file name of an item: write and remove give a VaultError without a path, and leave no temporary file | `vault::a_folder_or_a_pipe_at_the_place_of_an_entry_is_left_as_it_was` |
| a named pipe at the file name of an item: write and remove give a VaultError at once and leave it as it was | `vault::a_folder_or_a_pipe_at_the_place_of_an_entry_is_left_as_it_was` |
| a name that is not a text is refused with a VaultError, never a TypeError, and nothing is written | `vault::the_recorded_answers`; Rust has no such name |
| listItems sorts two entries whatever order their file names give: by name, and by type first | `vault::two_entries_are_sorted_whatever_their_file_names` |

## test/keychain.test.js

| Case | Covered by |
| --- | --- |
| securityBin and secretToolBin: the override for tests, else the program name | `paths` of ksp-base |
| the service is ksproxy and the time limit is 10 seconds | `keychain::the_program_of_a_machine` |
| keychainProgram: security on macOS, secret-tool on Linux with a session bus, else none | `keychain::the_program_of_a_machine` |
| security, secret-tool: a saved key is loaded back, a missing one is missing | `keychain::a_saved_key_is_loaded_back` |
| security, secret-tool: a keychain that cannot be reached is unreachable, and a save there does not throw | `keychain::a_keychain_that_does_not_answer_is_unreachable` |
| security, secret-tool: a program that is not there is unreachable | `keychain::a_keychain_that_does_not_answer_is_unreachable` |
| security: the exact arguments and standard input, the key on standard input only | `keychain::the_key_is_on_standard_input_only` |
| secret-tool: the exact arguments and standard input, the key on standard input only | `keychain::the_key_is_on_standard_input_only` |
| every call has the time limit and the env given, and the program of the env | `keychain::a_program_that_hangs_is_ended_at_the_limit`, `keychain::the_key_is_on_standard_input_only` |
| the answers of the programs: one line end taken off, exit codes, empty text | `keychain::the_answers_of_the_programs` |

## test/vault-access.test.js

| Case | Covered by |
| --- | --- |
| the texts and the scrypt numbers | each text in the test of its case, `vault_access::the_defaults` |
| keychain on darwin, linux: the first write makes key.json, and a second object reads it back | `vault_access::the_first_write_makes_a_store_with_the_keychain` |
| keychain on darwin, linux: the key reaches the keychain on stdin only | `vault_access::the_first_write_makes_a_store_with_the_keychain` |
| keychain on darwin, linux: unreachable, missing item, and a wrong key are locked | `vault_access::a_keychain_that_fails_is_locked` |
| keychain: a key.json of security read on linux, or with no session bus, cannot be reached here | `vault_access::a_keychain_of_another_machine_cannot_be_reached` |
| keychain: a key.json whose check is a sealed file of another kind cannot be read | `vault_access::a_key_file_is_taken_or_refused_as_in_node` |
| a keychain that does not answer while the store is made gives a passphrase store | `vault_access::a_keychain_that_does_not_keep_the_key_gives_a_passphrase_store` |
| a keychain that gives back another text than the one saved gives a passphrase store | `vault_access::a_keychain_that_does_not_keep_the_key_gives_a_passphrase_store` |
| passphrase: making asks twice, an empty answer is refused once, and key.json holds no passphrase and no key | `vault_access::making_asks_twice_and_keeps_no_passphrase` |
| passphrase: two different answers three times lock the store and make no key.json | `vault_access::a_new_passphrase_that_is_not_given_locks` |
| passphrase: three empty answers, or a cancel at either prompt, lock the store | `vault_access::a_new_passphrase_that_is_not_given_locks` |
| passphrase: making without a terminal is locked without a question | `vault_access::a_new_passphrase_that_is_not_given_locks` |
| passphrase: unlocking with the right passphrase, after two wrong ones, and three wrong ones | `vault_access::unlocking_takes_three_tries` |
| passphrase: a cancelled question locks, and no terminal locks without a question | `vault_access::unlocking_takes_three_tries` |
| passphrase: two reads at once ask once, inside one exclusive | `vault_access::two_reads_at_once_ask_once` |
| passphrase: a key wrapped with the right passphrase that is not 32 bytes cannot be read | `vault_access::a_wrapped_key_of_another_length_cannot_be_read` |
| a key.json that cannot be read is locked with its own text | `vault_access::a_key_file_is_taken_or_refused_as_in_node` |
| a key.json whose sealed key does not open with the right passphrase is a wrong passphrase | `vault_access::a_wrapped_key_of_another_length_cannot_be_read` |
| only when needed: without key.json nothing runs and nothing is asked | `vault_access::without_a_store_nothing_runs_and_nothing_is_asked` |
| write, read, remove, list and itemPath on a store | `vault_access::the_functions_on_a_store` |
| itemPath without a store makes it, as a write does | `vault_access::the_file_of_an_entry_makes_the_store` |
| a damaged item: the fixed text of a secret, and of a login, and the place in list | `vault_access::the_functions_on_a_store` |
| a folder at the place of an item: write and remove give the fixed text of the store | `vault_access::the_functions_on_a_store` |
| an error of the store is its fixed text, and any other error of a file is a fixed text too | `vault_access::the_functions_on_a_store`, `vault_access::an_error_of_the_file_system_is_a_fixed_text` |
| two makers at once: one key.json, and both values readable through either object | `vault_access::two_makers_at_once_make_one_key`, `tests/both.rs` |
| a key.json made by another maker first is unlocked, and this key is dropped | `vault_access::the_store_of_another_maker_is_unlocked` |
| a hard link that fails for another reason than an existing key.json: the store is not made, no temporary file | `vault_access::a_key_file_that_cannot_be_linked`, `vault_access::a_store_that_cannot_be_made` |
| a store whose folder cannot be made is not made, with a text that holds no path | `vault_access::a_store_that_cannot_be_made` (not as root) |
| a file that appears at the place of the vault, state folder while the passphrase is typed: the store is not made | `vault_access::a_store_that_cannot_be_made` |
| remove in a store folder that cannot be changed gives a fixed text | `vault_access::an_error_of_the_file_system_is_a_fixed_text` (not as root) |
| an error of ksproxy in a write is thrown on, not hidden as the store cannot be written | Rust has no such value: a value is JSON |
| the texts of a store that cannot be written or read | the tests of their cases |
| a keychain that took the key but did not give it back: the passphrase store has a new key | `vault_access::a_keychain_that_does_not_keep_the_key_gives_a_passphrase_store` |
| the scrypt numbers at the upper borders are accepted by the check | `vault_access::a_key_file_is_taken_or_refused_as_in_node` |
| a terminal whose note throws: unlocking and making give the store is locked | a terminal of Rust gives a cancel and no error: `vault_access::unlocking_takes_three_tries` |
| an error of ksproxy inside the questions is thrown on, not hidden as the store is locked | Rust has no such answer: it is text |
| a terminal whose ask, exclusive, exclusive-async fails: the store is locked, and nothing more is asked | as for note |
| the defaults: process.platform, run, the time of now and SCRYPT | `vault_access::the_defaults` |
| a stop after the save, the load of the keychain program makes no store and writes nothing | `vault_access::after_a_stop_nothing_is_made` |
| a stop before the publish of a passphrase store makes no store | `vault_access::after_a_stop_nothing_is_made` |
| a stop after the store was unlocked writes no item, and a terminal without stopped counts as not stopped | `vault_access::after_a_stop_nothing_is_made` |
| read gives the store cannot be read, not the damaged-value text, when the file system does not let it read | `vault_access::an_error_of_the_file_system_is_a_fixed_text` (not as root) |
| an error of the file system while an item is read, ERR_FS_ codes included, is the fixed text; any other is thrown on | `vault_access::an_error_of_the_file_system_is_a_fixed_text`; Rust has no other error there |
| fileSystemError gives the fixed text for a code that starts with ERR_FS_, and throws any other ERR_ code on | as the case before |
| needsPassphrase: true for a passphrase store not unlocked yet, false once the key or a failure is kept | `vault_access::whether_a_read_would_ask` |
| needsPassphrase: true while the question of an unlock waits | `vault_access::while_the_question_waits` |
| needsPassphrase: false without key.json, for a keychain store, and for a key.json that cannot be read; it runs nothing | `vault_access::whether_a_read_would_ask`, `vault_access::a_key_file_is_taken_or_refused_as_in_node` |
| forgetLock: after three wrong passphrases or a cancel, the next read asks again | `vault_access::a_forgotten_lock_is_asked_again` |
| without forgetLock a failure stays kept, as before | `vault_access::unlocking_takes_three_tries` |
| forgetLock never forgets the other failures: no terminal, the keychain, its key, key.json | `vault_access::the_other_failures_are_never_forgotten` |
| forgetLock never drops an unlock that is still running, nor an error of ksproxy | `vault_access::while_the_question_waits` |
| forgetLock after a cancelled new passphrase: the store is not made, and the next write asks again | `vault_access::a_forgotten_lock_is_asked_again` |
| forgetLock on an object never used does nothing, and needsPassphrase reads no item and no secret | `vault_access::without_a_store_nothing_runs_and_nothing_is_asked`, `vault_access::whether_a_read_would_ask` |
| a passphrase question inside ctrlCCancels: Ctrl-C gives the store is locked without SIGINT, and forgetLock asks again | `terminal::the_questions_of_the_store`, `terminal::a_ctrl_c_in_a_block` |
| a passphrase question inside ctrlCCancels ends at once when its stop fires | `terminal::the_questions_of_the_store`, `terminal::a_ctrl_c_in_a_block` |
| a passphrase question outside ctrlCCancels: Ctrl-C stops the process as before | `terminal::the_questions_of_the_store`, `terminal::a_ctrl_c_in_a_block` |
| unlock: wrong then right keeps raw mode on between the tries, and the lender is told once | `terminal::the_questions_of_the_store`, `terminal::a_ctrl_c_in_a_block` |
| unlock: text typed between two tries is the next try, never echoed, and a Ctrl-C there (2 cases) | `terminal::the_questions_of_the_store`, `terminal::a_ctrl_c_in_a_block` |
| making a store: its questions are one block, raw mode on once | `terminal::the_questions_of_the_store`, `terminal::a_ctrl_c_in_a_block` |
| namesIfOpen: no store gives [], and it never asks, calls a program or makes the store | `vault_access::without_a_store_nothing_runs_and_nothing_is_asked` |
| namesIfOpen: a locked store, one not opened yet and a key that failed give null, and ask nothing | `vault_access::unlocking_takes_three_tries`, `vault_access::the_functions_on_a_store` |
| namesIfOpen: once the key is held, only the secrets, as name and written, sorted, with no value or other type | `vault_access::the_functions_on_a_store` |
| namesIfOpen: an unreadable folder gives null | `vault_access::an_error_of_the_file_system_is_a_fixed_text` |

## test/secret-command.test.js

The recorded answers and random bytes of `valueOf` (`tests/cases/value_of.mjs`): `secret_command::the_value_in_the_bytes_of_a_source`. Each case below runs with the terminal and without it, where both exist.

| Case | Covered by |
| --- | --- |
| the limits are 120 seconds and 64 KiB | `secret_command::the_value_is_the_output_without_one_line_end` |
| one line end is taken off the output and the rest is kept | `secret_command::the_value_is_the_output_without_one_line_end`, `secret_command::the_value_in_the_bytes_of_a_source` |
| an output that is empty or only a line end is printed nothing | `secret_command::the_value_is_the_output_without_one_line_end` |
| a command that fails gives its exit code | `secret_command::a_command_that_fails` |
| a command that runs past its time limit took too long | `secret_command::a_command_that_fails` |
| a program that is not there could not start | `secret_command::a_command_that_fails` |
| a command killed from outside names the signal | `secret_command::a_command_that_fails` |
| a command that is stopped ends with the programs that it started | `secret_command::a_command_that_is_stopped_ends_with_its_programs`, also for a call that is dropped |
| an abort of the signal stops the command | `secret_command::a_command_that_is_stopped_ends_with_its_programs` |
| 64 KiB is a value, more than 64 KiB, a NUL character or bytes that are not UTF-8 are refused | `secret_command::an_output_that_cannot_be_used` |
| the output of a failed command is never in the result | the whole text is compared in every test |
| the command gets no other credential | `secret_command::what_the_command_gets` |
| the command runs with the terminal, the limits and the program as given, with no shell | `secret_command::what_the_command_gets`, `secret_command::an_output_that_cannot_be_used` |
| an output that did not end, as a child of the command still held it, is not taken as the secret | `secret_command::an_output_that_did_not_end_is_not_taken` |
| a call without env is the caller's mistake: it throws and runs nothing | `SecretRun::new` needs it |
| the terminal is the default: terminal true gives the runner the options of before | `secret_command::what_the_command_gets`; `exec` of ksp-base: `with_terminal_the_program_shares_the_group_and_the_streams` |
| without the terminal the runner gets terminal false and keepStdout, with the same limits | `secret_command::what_the_command_gets`, `secret_command::an_output_that_cannot_be_used` |
| without the terminal the input of the command is /dev/null; with it, the input of this process | `secret_command::what_the_command_gets`; `exec` of ksp-base |
| without the terminal the value is read again at each run | `secret_command::each_run_reads_the_value` |
| without the terminal the texts are those of the terminal | each test runs both ways |
| without the terminal a command killed from outside, or by the signal, names the signal | `secret_command::a_command_that_fails`, `secret_command::a_command_that_is_stopped_ends_with_its_programs` |
| without the terminal an output that did not end is not taken, and the child left behind is ended | `secret_command::an_output_that_did_not_end_is_not_taken` |
| without the terminal the stderr of the command is in no output and no result; with it, it reaches the terminal | `secret_command::what_the_command_gets`; `exec` of ksp-base |
| without the terminal a standard error past the limit stops the command as a standard output would | `secret_command::an_output_that_cannot_be_used` |

## test/secret-file.test.js

By random input against Node (`tests/cases/secret_file.mjs`): the names and contents of files, the texts of `hide`, and what is wrong with a kubeconfig, from raw text: `secret_file::random_input_is_answered_as_in_node`.

| Case | Covered by |
| --- | --- |
| write makes a folder 0700 and a file 0600 with one line end, whatever the umask | `secret_file::a_folder_and_a_file_of_this_user_alone`, `secret_file::whatever_the_umask` |
| one line end at the end; CR LF becomes LF in an ssh key only | `secret_file::random_input_is_answered_as_in_node` |
| writing again replaces the file in one step, and a wider folder is closed | `secret_file::a_folder_and_a_file_of_this_user_alone` |
| a link in the place of the file is replaced, never followed | `secret_file::a_folder_and_a_file_of_this_user_alone` |
| the name holds nothing that ssh or a shell reads as special, and two targets never share it | `secret_file::a_name_is_never_shared_and_an_unknown_key_is_refused` |
| an empty value is refused and writes nothing | `secret_file::a_name_is_never_shared_and_an_unknown_key_is_refused` |
| a folder that ssh would expand is refused for a key, not for another file | `secret_file::a_folder_that_ssh_would_expand_is_refused_for_a_key` |
| a link or a file in the place of the folder is refused, and no text holds a path | `secret_file::a_folder_that_is_not_ours_is_refused` |
| a failure to write names the secret and the code only | `secret_file::a_failure_names_the_secret_and_the_code_only` |
| a folder that cannot be made is an error | `secret_file::a_failure_names_the_secret_and_the_code_only` (not as root) |
| remove, removeAll, leftSecretFiles and removeSecretFiles | `secret_file::what_is_removed_and_what_is_left` |
| hide puts the name of the secret for each private path, also after the file is gone | `secret_file::random_input_is_answered_as_in_node`, `secret_file::the_files_of_a_target_and_the_end_of_the_run` |
| writeKubeconfig checks a private copy with kubectl and keeps only one that passes | `secret_file::a_kubeconfig_is_checked_first` |
| writeKubeconfig never passes on what kubectl printed or a path | `secret_file::what_kubectl_printed_is_never_passed_on` |
| a check that throws leaves no copy; checkKubeconfig needs env | a check of Rust does not throw; one that is dropped: `secret_file::a_check_that_was_overtaken_writes_nothing` |
| checkKubeconfig refuses relative paths and a current context that is not whole, naming the place | `secret_file::random_input_is_answered_as_in_node` |
| a check that was overtaken writes nothing | `secret_file::a_check_that_was_overtaken_writes_nothing`, `secret_file::a_stop_before_the_file_is_kept` |
| a folder reached through a link is hidden in both spellings | `secret_file::a_folder_reached_through_a_link_is_hidden_in_both_spellings` |
| a folder whose parent others can write is refused | `secret_file::a_folder_that_is_not_ours_is_refused` |
| many line ends that do not stand at the end take no long time | `secret_file::many_line_ends_take_no_long_time` |
| a link or a file in the place of the folder counts as left over | `secret_file::a_folder_that_is_not_ours_is_refused` |
| isSecretRef tells a reference of a source from a path | `refs` of ksp-base |
| place gives a path as it is, and writes the value of a reference | `secret_file::place_gives_a_path_or_writes_the_value` |
| place checks a kubeconfig with the env of secretFiles | `secret_file::place_gives_a_path_or_writes_the_value` |
| removeTarget removes every file of a target and only those; close ends every write | `secret_file::the_files_of_a_target_and_the_end_of_the_run` |
| fetchPrivate looks the value up first, and writes nothing after a stop | `traits::fetch_private` of ksp-base |

Rust alone: `secret_file::a_drop_removes_the_files`.

## test/private-files-errors.test.js, private-files-protect.test.js, private-files-start.test.js

| Case | Covered by |
| --- | --- |
| private-files-errors: every case | the parts ssh, kube and data: a shared connection, a proxy, a kafka client file. What they get from here, `C is empty`, is `secret_file::place_gives_a_path_or_writes_the_value` |
| private-files-protect: every case | `file_limits` of ksp-base (offLimits), the parts local, kube and data (their `decide`) |
| private-files-start: every case | the part start. What it gets from here: `secret_file::a_folder_and_a_file_of_this_user_alone`, `secret_file::what_is_removed_and_what_is_left`, `secret_file::the_files_of_a_target_and_the_end_of_the_run` |

## test/secret-sources.test.js

Random projects against Node (`tests/cases/secret_sources.mjs`): variables, commands, a store, answers and references, and random calls; every result, question, use of the store and line that is said is compared: `secret_sources::random_projects_do_as_in_node`. The store and the terminal of these tests fail when one is used inside the lock of the other.

| Case | Covered by |
| --- | --- |
| a set variable wins over a command, the store and a question | `secret_sources::random_projects_do_as_in_node` |
| an empty variable counts as not set | `secret_sources::random_projects_do_as_in_node` |
| a command wins over the store and a question | `secret_sources::random_projects_do_as_in_node` |
| the store wins over a question | `secret_sources::random_projects_do_as_in_node` |
| a failed command stops the lookup | `secret_sources::random_projects_do_as_in_node` |
| variables and commands never open the store | `secret_sources::random_projects_do_as_in_node` |
| a command runs inside exclusive with commandEnv, and once per name | `secret_sources::one_command_for_lookups_at_once`, `secret_sources::the_environment_of_bash` |
| a failed command runs once per name too | `secret_sources::random_projects_do_as_in_node` |
| the signal reaches the command | `secret_sources::a_stop_ends_the_command` |
| a name the store does not hold goes on to the question | `secret_sources::random_projects_do_as_in_node` |
| a locked store gives its text and asks nothing | `secret_sources::random_projects_do_as_in_node` |
| a damaged remembered value gives its text and asks nothing | `secret_sources::random_projects_do_as_in_node` |
| the question names the project and the target | `secret_sources::random_projects_do_as_in_node` |
| only a name that could not be asked for is marked unasked: an answer, a stop and a failed source are not | `secret_sources::random_projects_do_as_in_node`, `secret_sources::a_stop_meanwhile` |
| an empty or cancelled answer is not set, and is not asked again | `secret_sources::random_projects_do_as_in_node` |
| without a terminal, or for doctor, nothing is asked | `secret_sources::random_projects_do_as_in_node` |
| a stop asked while the question waited for the terminal asks nothing | `secret_sources::a_stop_meanwhile` |
| the lock is taken for the command and for the question, never one inside the other | `secret_sources::questions_wait_for_each_other`, `secret_sources::one_command_for_lookups_at_once` |
| remember writes only the typed names, once, and says so | `secret_sources::random_projects_do_as_in_node`, `secret_sources::one_question_for_a_name` |
| an empty answer is never remembered | `secret_sources::random_projects_do_as_in_node` |
| a write that fails says why the name was not remembered, once | `secret_sources::random_projects_do_as_in_node` |
| clear forgets every answer, so a typed name is asked again | `secret_sources::random_projects_do_as_in_node` |
| the label is empty by default | `secret_sources::random_projects_do_as_in_node` |
| no say line and no error text holds a value | `secret_sources::random_projects_do_as_in_node` |
| a stored value that is not a text, or is empty, cannot be read | `secret_sources::random_projects_do_as_in_node` |
| a stop asked while the command waited for the terminal runs nothing | `secret_sources::a_stop_meanwhile` |
| a write that throws stops no other name, and the first error is thrown after the list | a store of Rust gives its error and does not throw: `secret_sources::random_projects_do_as_in_node` |
| a lookup that threw stops no other name in remember, and its error is thrown after the list | a lookup of Rust does not throw; one that is dropped: `secret_sources::a_dropped_lookup_keeps_nothing` |
| a stop asked before the lookup reads no store and asks nothing | `secret_sources::random_projects_do_as_in_node` |
| remember writes nothing and says nothing once a stop was asked | `secret_sources::random_projects_do_as_in_node` |
| commandsOnTerminal is true by default: the command runs on the terminal, inside exclusive, as before | `secret_sources::one_command_for_lookups_at_once` |
| commandsOnTerminal false: the command runs without the terminal and never enters exclusive | `secret_sources::one_command_for_lookups_at_once` |
| commandsOnTerminal false: a command runs while another holds the terminal | `secret_sources::one_command_for_lookups_at_once` |
| commandsOnTerminal false: a failed command gives its text, and a stop runs nothing | `secret_sources::random_projects_do_as_in_node` |
| beforeStore is called once, before the first read of the store, also when that read fails | not ported: nothing in src/ gives `beforeStore`. `start` puts its `storeOfReconnect` around the store, for which `Store` is a trait |
| beforeStore is never called when the store is not read | not ported: nothing in src/ gives `beforeStore`. `start` puts its `storeOfReconnect` around the store, for which `Store` is a trait |
| without beforeStore the store is read as before | not ported: nothing in src/ gives `beforeStore`. `start` puts its `storeOfReconnect` around the store, for which `Store` is a trait |
| without the terminal no value is in an error text, and beforeStore is given nothing | `secret_sources::random_projects_do_as_in_node` |
| a beforeStore that throws is called again before the next read: the store is never read before it ran to its end | not ported: nothing in src/ gives `beforeStore`. `start` puts its `storeOfReconnect` around the store, for which `Store` is a trait |
| origins: each source word, in the order of the first lookup, with a date only for the store | `secret_sources::random_projects_do_as_in_node` |
| origins: a typed value remembered afterwards has the date of the write, one not remembered has none | `secret_sources::random_projects_do_as_in_node` |
| origins: a write that failed leaves a typed value without a date, and the clock is not read | `secret_sources::random_projects_do_as_in_node` |
| origins: the default clock gives a date of now for a remembered value | `secret_sources::with_the_store_of_ksproxy` |
| origins: a store item without a written text has no date; errors, empty answers and throws are left out | the store of Rust always gives the date; `secret_sources::random_projects_do_as_in_node` |
| origins: a reconnect that finds the name in the store now gives the store, and clear empties it | `secret_sources::with_the_store_of_ksproxy`, `secret_sources::one_question_for_a_name` |
| origins: it starts nothing: no question, no command, no store read; and no value, file or user is in it | `secret_sources::random_projects_do_as_in_node` |
| origins: a write that failed because a stop was asked says nothing and leaves the typed value without a date | `secret_sources::a_stop_during_the_write` |
| origins: names in skip are left out (a users variable), and a lookup that still runs is not waited for | `secret_sources::random_projects_do_as_in_node`, `secret_sources::a_lookup_that_still_runs` |

## test/secret-source-objects.test.js

| Case | Covered by |
| --- | --- |
| checkSource gives a frozen copy of each form | `credentials` of ksp-base (`check_source`) |
| checkSource refuses anything that is no object, and never repeats it | `credentials` of ksp-base (`check_source`) |
| checkSource refuses an unknown from and any other set of keys, and never repeats them | `credentials` of ksp-base (`check_source`) |
| checkSource: the name of secret and env has the rule of tokenEnv, and is never repeated | `credentials` of ksp-base (`check_source`) |
| checkSource: the path of file is absolute or after ~/, the args of bash one line; neither is repeated | `credentials` of ksp-base (`check_source`) |
| valueOf: one line end off, 1 byte to 64 KiB of UTF-8 without NUL | `secret_command::the_value_in_the_bytes_of_a_source` |
| secret: the store alone, never the variable or the command of the same name | `secret_sources::random_projects_do_as_in_node` |
| secret: not remembered, it is asked once in a terminal and remembered once | `secret_sources::one_question_for_a_name` |
| secret: no answer, or nothing that could ask, names the command that sets it | `secret_sources::random_projects_do_as_in_node` |
| secret: a locked store and a value that cannot be used give a text without the value | `secret_sources::random_projects_do_as_in_node` |
| secret: a typed value that cannot be used is not remembered | `secret_sources::random_projects_do_as_in_node` |
| secret: an old field and a source of one name share the store, the question and the write | `secret_sources::one_question_for_a_name`, `secret_sources::random_projects_do_as_in_node` |
| secret: a target that opened with the variable of an old field does not remember what was typed for a source | `secret_sources::random_projects_do_as_in_node` |
| after a stop, secret reads no store and asks nothing, and bash runs nothing | `secret_sources::random_projects_do_as_in_node` |
| beforeStore is told once for the old fields and the sources together, and never for the other sources | not ported: nothing in src/ gives `beforeStore`. `start` puts its `storeOfReconnect` around the store, for which `Store` is a trait |
| env: that variable and nothing else, not the command, the store or a question | `secret_sources::random_projects_do_as_in_node` |
| file: its content, also through a link, with one line end off | `secret_sources::the_content_of_a_file`, `secret_sources::random_projects_do_as_in_node` |
| file: a failure names no path and no content | `secret_sources::the_content_of_a_file`, `secret_sources::random_projects_do_as_in_node` |
| file and bash have no name, so origins leaves them out | `secret_sources::random_projects_do_as_in_node` |
| bash: the output of one line of shell, pipes included | `secret_sources::random_projects_do_as_in_node` |
| bash: a failure gives today's texts, never the output, the args or the standard error | `secret_sources::random_projects_do_as_in_node`, `secret_sources::the_environment_of_bash`, `secret_command::a_command_that_fails` |
| bash: its environment is commandEnv alone, and its input /dev/null without the terminal | `secret_sources::the_environment_of_bash` |
| bash: the variables that change what bash runs or prints do not reach it | `secret_sources::the_environment_of_bash` |
| bash on the terminal: the time limit, a stop ends every program of the line before the result | `secret_command::a_command_that_is_stopped_ends_with_its_programs`, `secret_command::a_command_that_fails`, `secret_sources::a_stop_ends_the_command` |
| bash on the terminal: a program that the line starts after the first signal ends too | `exec` of ksp-base (`tree`, `programs_below`, `end_programs`, `signal_each`) |
| programsBelow: every program below a root, no other program with its number, none when ps cannot run | `exec` of ksp-base (`tree`, `programs_below`, `end_programs`, `signal_each`) |
| programsBelow: a ps without lstart is asked again without it, and any start fits | `exec` of ksp-base (`tree`, `programs_below`, `end_programs`, `signal_each`) |
| programsBelow: ps runs in UTC whatever TZ is, as the start of a process is read | `exec` of ksp-base (`tree`, `programs_below`, `end_programs`, `signal_each`) |
| bash on the terminal: a listed program ends also when ps fails, sees another clock later | `exec` of ksp-base (`tree`, `programs_below`, `end_programs`, `signal_each`) |
| bash on the terminal: with a ps that fails at once, the line itself is still stopped | `exec` of ksp-base (`tree`, `programs_below`, `end_programs`, `signal_each`) |
| endPrograms: a program that keeps starting others ends with all of them | `exec` of ksp-base (`tree`, `programs_below`, `end_programs`, `signal_each`) |
| signalEach passes over a program that ended | `exec` of ksp-base (`tree`, `programs_below`, `end_programs`, `signal_each`) |
| bash: run once for each text, on the terminal inside its lock, with 120 seconds; at a reconnect without both | `secret_sources::one_command_for_lookups_at_once` |
| a whole file: the store alone, never a question, and the text names secrets set --from-file | `secret_sources::random_projects_do_as_in_node` |

## The other test/secret*.test.js

| Case | Covered by |
| --- | --- |
| secret-like: every case | `checks` and `shared` of ksp-base |
| secret-texts: notSetName reads every text of a missing secret or variable, and no other text | `refs` of ksp-base |
| secret-texts: a text of start names the key and the source, never a path or a line of bash | `refs` of ksp-base (`shown_ref`), `server_change` of ksp-base |
| secret-texts: a key that nothing was written for is named as a key of credentials | the part inventory |
| secret-texts: the other four cases | the parts screen and web |
| secret-wiring: every case | the parts http, data and mcpkind, and ksp-base (`http::header_name`) |
| secrets-cli: every case | the part commands (src/secrets-cli.js). What the store and the terminal do there: `vault_access` and `terminal` |
| secrets-from-file: an old field gets a value stored by --from-file without one final line end, and the store keeps the file; an old field says that a stored line end alone is empty | `secret_sources::random_projects_do_as_in_node` |
| secrets-from-file: a passwordEnv and a bearerEnv work with a token file that ends with a line end | `secret_sources::random_projects_do_as_in_node` for the value, the part http for the header |
| secrets-from-file: the other cases | the part commands (src/secrets-cli.js) |

## test/terminal.test.js

Random typing against Node (`tests/cases/terminal.mjs`): one question with random pieces of bytes, also of broken UTF-8, and blocks of questions with what is typed between them: `terminal::random_typing_is_read_as_in_node`. `on_a_real_terminal` has a terminal of its own (openpty), with the real streams and signals.

| Case | Covered by |
| --- | --- |
| readHidden never echoes and restores the terminal | `terminal::a_question_shows_nothing_and_gives_the_terminal_back`, `terminal::on_a_real_terminal` |
| readHidden takes a paste in one chunk | `terminal::random_typing_is_read_as_in_node` |
| readHidden takes buffers and a character split between two chunks | `terminal::random_typing_is_read_as_in_node` |
| readHidden: Backspace removes one character | `terminal::random_typing_is_read_as_in_node` |
| readHidden drops escape sequences and other control characters | `terminal::random_typing_is_read_as_in_node` |
| readHidden: a character cut just after Enter never starts the next read with a broken character | `terminal::random_typing_is_read_as_in_node` |
| readHidden drops the rest of a chunk after Enter | `terminal::random_typing_is_read_as_in_node` |
| readHidden: Ctrl-C cancels, tells the process once and restores the terminal | `terminal::a_question_shows_nothing_and_gives_the_terminal_back` |
| readHidden: the end of input, SIGTERM and SIGHUP cancel | `terminal::what_cancels_a_question_quietly`, `terminal::on_a_real_terminal`, `terminal::the_reader_tells_the_end_of_the_input` |
| readHidden: an input error is thrown and the terminal is restored | a failing input cancels the question (DIFFERENCES.md): `terminal::what_cancels_a_question_quietly` |
| readHidden: a terminal that is already gone does not hide the result | `Own` passes over a screen that is gone, and `RawMode` and `Reader` give no error at their end |
| readHidden: more than maxBytes typed gives an empty value, marked too long | `terminal::a_value_that_is_too_long`, `terminal::random_typing_is_read_as_in_node` |
| readHidden: no typed character is ever written to the output | `terminal::on_a_real_terminal` |
| makeTerminal: canAsk needs a TTY with setRawMode | `terminal::on_a_real_terminal` |
| makeTerminal: exclusive runs one after the other, also after an error | `terminal::turns_come_one_after_the_other` |
| makeTerminal: ask is readHidden on the terminal streams, note writes a line | `terminal::a_question_shows_nothing_and_gives_the_terminal_back` |
| readHidden: the first ending wins | `terminal::random_typing_is_read_as_in_node` |
| readHidden: Enter and Ctrl-C work inside an escape sequence | `terminal::random_typing_is_read_as_in_node` |
| makeTerminal: stop ends a read in progress, and an ask after it writes nothing and gives cancelled | `terminal::what_cancels_a_question_quietly`, `terminal::a_stop_from_before_asks_nothing` |
| readHidden: a stop signal that fires ends the read as cancelled, and a read without one is unchanged | `terminal::what_cancels_a_question_quietly` |
| readHidden: a stop signal that already fired gives cancelled at once, with no prompt and no raw mode | `terminal::a_stop_from_before_asks_nothing` |
| makeTerminal: stopped tells whether stop was called | `terminal::what_cancels_a_question_quietly` |
| makeTerminal: ask with a stop signal ends as cancelled when it fires, as for the end of input, without SIGINT | `terminal::what_cancels_a_question_quietly`, `terminal::a_stop_from_before_asks_nothing` |
| makeTerminal: the stop of the terminal still ends a question that has its own stop | `terminal::what_cancels_a_question_quietly` |
| makeTerminal: without ctrlCCancels a Ctrl-C in ask stops the process as before | `terminal::a_question_shows_nothing_and_gives_the_terminal_back` |
| ctrlCCancels: a Ctrl-C inside fn cancels only the question, and the terminal leaves raw mode | `terminal::a_ctrl_c_in_a_scope_cancels_only_its_question` |
| ctrlCCancels: an answer inside fn is given as usual | `terminal::a_ctrl_c_in_a_scope_cancels_only_its_question` |
| ctrlCCancels: a question asked outside fn while fn runs keeps Ctrl-C as a stop | `terminal::a_ctrl_c_in_a_scope_cancels_only_its_question` |
| ctrlCCancels: a question that fn left running stops the process at a Ctrl-C once fn ended | `terminal::a_ctrl_c_in_a_scope_cancels_only_its_question` |
| ctrlCCancels: stop ends a waiting question at once, and it reads nothing more | `terminal::the_questions_of_the_store`, `terminal::a_stop_ends_a_block` |
| ctrlCCancels: a stop that fired before asks nothing, and the stop of the terminal still ends a question | `terminal::what_cancels_a_question_quietly` |
| ctrlCCancels: a throw of fn reaches the caller, and Ctrl-C stops the process again afterwards | the work of Rust does not throw; the scope ends with it also when it is dropped |
| lendInput: ask calls stop before it takes the input and again after it gave it back | `terminal::a_question_shows_nothing_and_gives_the_terminal_back` |
| lendInput: an ask that takes no input calls neither, and a second lender takes the place of the first | `terminal::a_stop_from_before_asks_nothing`, `terminal::before_a_block_takes_the_input` |
| lendInput and ctrlCCancels: a Ctrl-C inside fn gives the input back and emits no SIGINT | `terminal::a_ctrl_c_in_a_scope_cancels_only_its_question` |
| ctrlCCancels: a question asked after fn ended, by a timer made inside fn, sees neither the scope stop nor its Ctrl-C rule | `terminal::a_ctrl_c_in_a_scope_cancels_only_its_question` |
| ctrlCCancels: a question left open when fn ended is not ended by the scope stop afterwards | `terminal::a_ctrl_c_in_a_scope_cancels_only_its_question` |
| a block: right at the first try keeps raw mode until the key is computed, and drops what was typed then | `terminal::a_block_keeps_raw_mode_to_its_end`, `terminal::on_a_real_terminal` |
| a block: wrong then right, raw mode on once, and text typed between two tries is the next answer | `terminal::a_block_keeps_raw_mode_to_its_end`, `terminal::on_a_real_terminal` |
| a block: three wrong tries, raw mode on once | `terminal::a_block_keeps_raw_mode_to_its_end` |
| a block: a Ctrl-C typed between two tries acts as one in the next question, inside, outside ctrlCCancels | `terminal::a_ctrl_c_in_a_block` |
| a block: a Ctrl-C typed after the last answer, inside, outside ctrlCCancels | `terminal::a_ctrl_c_in_a_block` |
| a block: a Ctrl-C in a question, inside, outside ctrlCCancels, ends the block with raw mode off | `terminal::a_ctrl_c_in_a_block` |
| a block: a Ctrl-C in a question outside ctrlCCancels gives SIGINT after raw mode is off, also when the block goes on | `terminal::a_ctrl_c_in_a_block` |
| a block: text dropped at its end never reaches a later question, which gets only what is typed for it | `terminal::a_block_keeps_raw_mode_to_its_end`, `terminal::on_a_real_terminal` |
| a block: a stop while the key is computed ends it at once, and nothing more is read or written | `terminal::a_stop_ends_a_block` |
| a block: a stop in a question ends the question first, then raw mode goes off | `terminal::what_cancels_a_question_quietly` |
| a block: a stop that fired before takes no input, and a block that asks nothing takes none either | `terminal::a_stop_from_before_asks_nothing` |
| a block: the end of input between two tries cancels the next question quietly | `terminal::random_typing_is_read_as_in_node` |
| a block: a throw while the key is computed, or a raw mode that cannot be set, ends with raw mode off | `terminal::without_raw_mode_nothing_is_read`; a panic of the work, and a turn that is dropped: `terminal::on_a_real_terminal`, `terminal::what_cancels_a_question_quietly` |
| a block: a lender whose stop throws: no input is taken and nothing is given back | a lender of Rust does not throw |
| a block: the lender is told once per block, before raw mode goes on and after it went off | `terminal::a_block_keeps_raw_mode_to_its_end` |
| a single question keeps the events of before, and its lender is told around it | `terminal::a_question_shows_nothing_and_gives_the_terminal_back` |
| a block: a terminal already gone at the end does not hide the answer, and the lender is told | as `a terminal that is already gone does not hide the result` |
| ctrlCCancels: beforeBlock is called once before the first prompt of each block of fn, and never for a single question | `terminal::before_a_block_takes_the_input` |

## test/exec-terminal.test.js

| Case | Covered by |
| --- | --- |
| every case | `exec` of ksp-base (`with_terminal_the_program_shares_the_group_and_the_streams` and others) |

## test/credentials.test.js, test/credentials-start.test.js

The four functions of src/credentials.js are in ksp-base: `credentialRefs` in `credentials`, `secretNameOf`, `isPlainUser` and `shownRef` in `refs`.

| Case | Covered by |
| --- | --- |
| every kind with a password or a token takes it from credentials, and names its source in the place of a variable | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| the auth of an http target made from credentials is one of its own forms | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| a plain user of postgres and mysql is the user of the target; a user from a source is as userEnv | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| a uri from credentials: the string names the server, the user and the password of the entry win | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| kubeconfig, identityFile and clientConfig take a file, as the plain field does | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| a whole file from another source keeps its reference in the field, is looked up as a secret, and is no file to protect | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| one key file of a source behind one server is one connection, two are refused | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| a new cluster of the port forwards takes a kubeconfig from a source; the same source is the same cluster | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| a tunnel takes password and identityFile in its own credentials | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| a new server and a new cluster of the port forwards take credentials, a way to a target takes none | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| env of a command target and of a local mcp server takes a source object per variable | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| a reviewer takes apiKey | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| only a user takes a plain text; every other key refuses it without repeating it | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| old and new for the same key in one entry are refused | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| the shape of credentials | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| the combinations of an http target | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| the rules of the old fields hold for the keys, and their texts name the keys | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| the old fields keep working, and each is named once with its new form | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| the old fields of a reviewer and of a port forward are said with their names | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| a command of secrets is for an old field only | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| credentialVariables: the keys of secret and env sources, never a file, a bash source or a plain user | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| a copy of an inventory has no references, so it throws rather than miss one | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| secretNameOf: a variable, the key of secret and env, and nothing for the other sources | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| credentialRefs: one reference for one source, the field by the name that asks | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| a file source is a file no local target may reach, in this inventory and in every other one | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| lookup reads the source of a reference, and its error names the key of credentials | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| a value of many lines is hidden line by line, the lines of 8 characters or more | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| the web page lists the names of secrets of sources, and no file or command | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| a target and its tunnel keep their own sources, also when both have the same name | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| a lookup names the key that asked: of the target, of its tunnel, and a header by its number | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| a key that is needed and not given is said as needed | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| the way out of a refused password is one that can be typed, for every source | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| lines are hidden also without their indent, and fast when there are thousands | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| a refusal of a kind about a plain user names credentials.user; a kind without keys keeps its words | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| a password that a server refused is one, however its name is written; a source without a name is its own | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| passwordEnv and a secret source of the same name behind one server are not the same, and the refusal says why | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| one source for the two keys of one login is refused, in every kind that has them | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| lines that start with many blanks are found fast, and still hidden, with and without their indent | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| an old field and credentials that name one variable for the two keys of one login are refused | `credentials` and `refs` of ksp-base, with the kinds and the parts that the case calls |
| credentials-start: every case | the part start |
