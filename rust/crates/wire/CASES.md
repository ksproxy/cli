# The cases of the JavaScript tests of the part wire

Each `test('...')` of the JavaScript files, and the Rust test that covers it. A test without a file is in `src/<file>/tests.rs`. "Part NAME" says that the case is about code of another part, which covers it.

`random_*` are the files `tests/random_*.rs`: random input, whole and broken, against what Node answered. `tests/random/make.sh NAME` makes the input and the answers again.

Lines without a test are named at each file.

## test/token.test.js

Recorded answers (`the_recorded_answers`): `expiryWarning`, `sameDigest`, `tokenPath`. Random: `random_token` (6,000 files). Lines without a test: none.

| Case | Covered by |
| --- | --- |
| the constants of the token and its folder, the same for every project | `the_constants_and_the_folder_are_the_same_for_every_project` |
| newToken makes ksp_ and 43 base64url characters, and keeps only its digest, with modes 0600 and 0700 | `a_new_token_keeps_only_its_digest` |
| newToken without a project or with one writes the same file, and a new token replaces the old one | `a_new_token_replaces_the_old_one_for_every_project` |
| checkToken gives each of its six answers | `check_token_gives_each_of_its_answers` |
| a file that cannot be read, or that is not exactly a token record, never lets a token in | `a_file_that_is_no_record_never_lets_a_token_in`, `random_token` |
| a root state folder that is a file makes the token unreadable, not absent | `a_state_folder_that_is_a_file_is_unreadable_and_not_absent` |
| sameDigest compares two digests of any length without throwing | `same_digest_takes_any_length` |
| tokenState gives none, ok, revoked and expired with the record | `token_state_gives_each_state_with_its_record` |
| noteUse writes the last use at most once a minute, in place, and never throws | `a_use_is_written_at_most_once_a_minute_and_in_place` |
| noteUse writes unknown for an address that is not a short printable text | `an_address_that_is_no_short_printable_text_is_unknown` |
| a revoke replaces the file, so a later note of use, which writes in the file it opened, cannot undo it | `a_use_noted_after_a_revoke_cannot_undo_it` |
| revokeToken: none, revoked, already | `revoke_none_revoked_already` |
| tokenLines for each state, never with the token | `the_lines_of_each_state_never_hold_the_token` |
| expiryWarning in the last 30 days only, and not for a revoked or expired token | `the_warning_comes_in_the_last_30_days_only` |
| ksproxy token prints the dates, never the token, and says when there is none | part commands; the lines: `the_lines_of_each_state_never_hold_the_token` |
| ksproxy token revoke: revoked, already, none, from any terminal | part commands; the answers: `revoke_none_revoked_already` |
| ksproxy token and token revoke with a file that cannot be read say so and exit 1 | part commands; the answer: `a_file_that_is_no_record_never_lets_a_token_in` |
| any other word after token, and --project, is a usage error | part commands |
| the usage lists the two token commands and the name default | part commands |
| takeProject takes the name default as no project, and still refuses the flag twice | part commands |
| init --project default writes inventory.json, never projects/default.json | part commands |
| check --project default reads inventory.json, and is refused while projects/default.json exists | part commands |
| status --project default is status without a project: every live session | part commands |
| log --project default reads the default log folder, and is refused while p/default exists | part commands |
| the other inventories still read projects/default.json, for its secret files and its ports, for every command | part inventory |
| a session folder p/default is never a project: the default session is listed once | `ksp-base`, `projects` |
| every write of token.json gives exactly TOKEN_FILE_BYTES bytes, and a note of use never changes the size | `every_write_gives_a_file_of_the_same_size` |
| the largest record there can be fits in TOKEN_FILE_BYTES: times of 27 characters and 64 characters that JSON escapes | `the_largest_record_fits` |
| noteUse writes exactly the length of the file it read, and nothing when the record would not fit in it | `a_use_never_changes_the_size_of_a_strange_file` |
| revokeToken reads the file again just before its rename, and starts over when a new token came in between | `a_revoke_starts_over_when_a_new_token_came_in_between` |
| revokeToken starts over when the file goes between its read and its rename, and then finds no token | `a_revoke_finds_no_token_when_the_file_goes_in_between` |
| revokeToken tries three times; the third revokes the record it read, so a token made after that read fails closed | `the_third_try_of_a_revoke_fails_closed` |
