# The cases of the JavaScript tests of the part ssh

Files that are not listed yet belong to a JavaScript file that is not ported yet.

Random calls: `tests/random/make-*.mjs` makes them with the answers of Node, a small file of each stands beside it, and `KSPROXY_RANDOM` names a folder with larger ones (`words-1.jsonl.gz` and so on).

## test/ssh-connection-words.test.js

| Case | Covered by |
| --- | --- |
| connectionNames: the words of the host, the flags that name a connection and the settings that do | `words::connection_names_answers_as_node` |
| a line that names the host, user, port, a jump host and an address shows none of them | `words::a_line_that_names_the_connection_shows_none_of_it` |
| a line without them is unchanged, a port is only a whole number, and the longest name goes first | `words::a_line_without_them_stays_a_port_is_a_whole_number_and_the_longest_name_goes_first` |
