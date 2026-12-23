# The cases of the JavaScript tests of the part secrets

A test is named by its module and function, `vault::a_round_trip` being `src/vault/tests.rs`. What Rust's types rule out (a key that is no buffer, a name that is a number) has no test of its own.

**Against Node, by random input:** `tests/cases/vault.mjs` writes entries with src/vault.js, and changed, cut, swapped and handmade files, from raw text, with what Node answers; `vault::random_files_open_and_are_refused_as_in_node` reads them, and seals each again with the nonce of Node, which must give Node's text byte for byte: so each side opens what the other wrote. A second argument of the script makes a larger file that is not kept (`KSPROXY_VAULT_CASES`).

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
