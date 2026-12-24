# The cases of the JavaScript tests of the kind mssql

"Recorded" is an answer of `rust/answers/kinds.mssql.*`, checked by `tests/answers_mssql.rs`. Beside them: `statements.jsonl.gz` (6000 random word lists, `statements.js` and `mssqlWriting`) and `runs.jsonl.gz` (every byte that sqlcmd gets, 120 random targets and statements, `tests/runs_mssql.rs`).

## test/mssql-kind.test.js

| Case | Covered by |
| --- | --- |
| mssql is a brokered kind without a flag and meets the contract | crate `ksp-kinds` (`contract`, `node_list`), recorded `default.validate` |
| an entry has port 1433, read-only and no TLS when it names none | recorded `default.validate` (`answers_mssql`) |
| an entry takes verify and require only, and a host is one name or address | recorded `default.validate` (`answers_mssql`) |
| the run of a call: the arguments, the file and the environment | `calls_mssql::the_run_of_a_call_the_arguments_the_file_and_the_environment` |
| each call has a marker of its own | `calls_mssql::each_call_has_a_marker_of_its_own` |
| each tls gives sqlcmd its own options: none disables encryption, require skips the check, verify checks | `calls_mssql::each_tls_gives_sqlcmd_its_own_options` |
| require adds -C, a tunnel dials the loopback address under the real name, a CA file goes in SSL_CERT_FILE | `calls_mssql::a_tunnel_dials_the_loopback_address_under_the_real_name`, `each_tls_gives_sqlcmd_its_own_options` |
| a call passed only when sqlcmd ended with 0 and the last line is the marker, which is cut | `calls_mssql::a_call_passed_only_with_0_and_the_marker_last_which_is_cut` |
| a line that only looks like a marker is neither taken as one nor cut | `mssql::marker::tests`, recorded `passed, cleanStdout` (`answers_mssql`) |
| open knows the program by its --version and refuses any other sqlcmd | `calls_mssql::open_knows_the_program_by_its_version_and_refuses_any_other_sqlcmd` |
| open of a tunnelled target asks through the tunnel | `calls_mssql::open_of_a_tunnelled_target_asks_through_the_tunnel` |
| the doctor check asks select 1 and checks the program first | `calls_mssql::the_doctor_check_asks_select_1_and_checks_the_program_first` |
| the version of sqlcmd | recorded `sqlcmdVersion` (`answers_mssql`) |
| the server in the answer to select @@version | recorded `mssqlServer` (`answers_mssql`) |
| the forms in which sqlcmd can show a password | recorded `mssqlPrintedForms` (`answers_mssql`) |
| a command of sqlcmd at the start is refused, whatever the rules say | recorded `default.decide` |
| a read-only target takes texts that start with SELECT or WITH and hold no statement word | recorded `default.decide`, `mssqlWriting` |
| the block list and the words of the log | recorded `default.decide`, `default.wordPlaces` |
| a rule that a read-only target stops gets a warning | recorded `default.ruleWarnings` (`answers_mssql`) |
| the agent notes of a target speak of T-SQL | recorded `default.agentSection` (`answers_mssql`) |
| a portforward gives an mssql target its host and port | crate `ksp-inventory` |
| the rule tester makes examples for an mssql target | crate `ksp-start` (the rule tester) |
| the web page reads an mssql command as SQL and names its test field Query | the web page is JavaScript |
| the web page leaves out the tls that is the default of the entry | crate `ksp-web` (`fields`) |
| a certificate that does not verify, which sqlcmd says on its standard output, skips the target and fails the doctor check | `calls_mssql::a_certificate_that_does_not_verify_skips_the_target_and_fails_the_doctor_check` |
| the doctor check shows the first line that a failed sqlcmd printed, without the password or a user from a variable | `calls_mssql::the_doctor_check_shows_the_first_line_of_a_failed_sqlcmd_without_a_secret`, `the_doctor_line_hides_the_user_of_a_variable_before_the_password` |
| a server that demands encryption skips a target without TLS and says which tls to set | `calls_mssql::a_server_that_demands_encryption_or_has_none_skips_the_target` |
| the same words are no demand of encryption when the target has TLS | recorded `sqlcmdFailure` (`answers_mssql`) |
| a statement word after the first passes only when a rule writes it out, on every target | recorded `default.decide` |
| a literal rule or a * value never holds a second statement | recorded `default.decide` |
| the words that belong to the first statement pass under an open rule | recorded `default.decide` |
| only those places are exempt: the same word anywhere else is a second statement | recorded `default.decide` |
| the words of an option hint are no statement, on a read-only target too | recorded `default.decide` |
| no rule gets a warning for the second statement | recorded `default.ruleWarnings` (`answers_mssql`) |
| each word of a first statement passes once and only at its place | recorded `default.decide` |
| a run that ended with another code than 0 did not pass, also when its last line is the marker | `mssql::marker::tests` |
| a failed doctor check where sqlcmd printed nothing says the verdict alone, and every place of a secret is hidden | `calls_mssql::the_doctor_check_shows_the_first_line_of_a_failed_sqlcmd_without_a_secret` |
| on a read-only target no other first word than SELECT and WITH passes, VALUES neither | recorded `default.decide` |
| SQLCMDPASSWORD is the only variable of sqlcmd that holds the password | `calls_mssql::the_run_of_a_call_the_arguments_the_file_and_the_environment` |
| a connection reset in the handshake is the same demand of encryption | `calls_mssql::a_server_that_demands_encryption_or_has_none_skips_the_target` |
| a server without encryption skips a target with tls require or verify | `calls_mssql::a_server_that_demands_encryption_or_has_none_skips_the_target` |
| IF EXISTS right after DROP and its object, or after DROP COLUMN or CONSTRAINT, is part of that statement | recorded `default.decide` |
| a second SET is not that of UPDATE STATISTICS or of ALTER DATABASE | recorded `default.decide` |
| only INTO is exempt right after INSERT or MERGE | recorded `default.decide` |
| MERGE right before JOIN is a join hint, on a read-only target too | recorded `default.decide` |
| more words that belong to an ALTER or CREATE, each with a second statement behind it that is refused | recorded `default.decide` |
| a DELETE or a SET away from its place is refused | recorded `default.decide` |
| on macOS a target with caFile is not opened, and the doctor check, validate and check say the same | `calls_mssql::on_a_mac_a_way_out_names_the_keychain_and_a_ca_file_is_refused` |
| on macOS tls verify without caFile and tls require stay as they are, and on Linux a caFile works | `calls_mssql::on_a_mac_tls_without_a_ca_file_stays_as_it_is_and_on_linux_a_ca_file_works` |
| a target that names no user or password in its secrets keeps the problem of the shared kind for validate | `calls_mssql::on_a_mac_a_way_out_names_the_keychain_and_a_ca_file_is_refused` |
| without a platform the hooks take that of the process | the trait methods call the `_on` forms with `paths::PLATFORM` |
| each condition of an exempt word is needed | recorded `default.decide` |
| IF EXISTS passes only right after the one phrase that names the kind of object | recorded `default.decide` |
| on macOS the bundle of the extra CAs is left out: of the opening line, of open and of the doctor check | `calls_mssql::on_a_mac_the_bundle_of_the_extra_cas_is_left_out` |
| on macOS a way out names the keychain or "verify" alone, never caFile | `calls_mssql::on_a_mac_a_way_out_names_the_keychain_and_a_ca_file_is_refused`, `on_a_mac_the_way_out_of_a_demand_of_encryption_names_verify_alone` |

## test/mssql-server.test.js

| Case | Covered by |
| --- | --- |
| the SERVER texts of the tsql fixture, on a real server | none: it needs a SQL Server (group m of `scripts/e2e.sh`); the texts of the fixture are read by the leaf sql-reader |
