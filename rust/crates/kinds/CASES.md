# The list of all kinds: what is checked, and by what

`ksp_kinds::all()` is `KINDS` of src/kinds/index.js. It holds the kinds that are ported. Open: `kubernetes` and `mcp`
(`tests/common`, `OPEN`; `the_list_holds_all_fourteen_kinds` is ignored until then).
The other functions of index.js are methods of `ksp_base::traits::Kinds` (`by_key`, `by_flag`, `by_tool`, `flagged`,
`by_cli_name`, `secret_files_of`, `cli_name`, `count_of`).

## test/kind-contract.js (`tests/contract.rs`, `tests/contract_check`)

| Check of the JavaScript | In Rust |
| --- | --- |
| each name is a text, the flag may be left out | type: `Names` (`&'static str`, `flag` an `Option`); that none is empty: `check` |
| names unique, their form, the length of the label, reserved flags, the name on the command line, identifiers of two kinds | `check` |
| `decide`, `agentSection`, `validate`, `openingMessage`, `open`, `record`, `downMessage` are functions | type: the trait has no default for them |
| each optional function is a function or left out | type: each has a signature and a default |
| `brokered` is true or left out | type: `bool` |
| a brokered kind has `perform`; `probe` is a function | `check`; type |
| a brokered kind has no `command` and no `state` | `check`, on the functions that the kind writes (read from its source) |
| another kind has `command` | `check` |
| another kind has `state` | not asked: the default answers "up" |
| `perform`, `probe` and the like only for a brokered kind | `check` |
| the tunnel fields and functions that exclude or need each other | `TunnelWay` is one value; the functions beside it: `check` |
| a sample of a brokered kind has no tunnel | `check` |
| `backMessage`, `toolBullet` names the tool, `cutHint` is one line | type; `check` |
| `close`, `closeLimit`, `closeMs`, `onCloseTimeout` | `CloseLimit` holds name and limit; together with `close`: `check` |
| `tool.name`, `nameKey`, `detailKey`, `detailIsArray`, `listed`, `detailShape` | type: `Tool`, `Detail`, `listed() -> bool` |
| the definition: name, the name argument, the detail argument; an object call | `check` |
| `auditedDetail` and `detailText` only for an object call | `check`, on what the two give |
| `sample` is a list, `validate` sets `kind` | type; `check_validate` |
| (not in the JavaScript) `record` gives the key of its own kind | `every_kind_records_its_own_key` |
| `shownSecrets` names variables of `secrets` | `check_validate` |
| (not in the JavaScript) each kind writes the functions that the kind of Node has | `every_kind_writes_the_hooks_that_the_kind_of_node_has` |

## test/kinds-contract.test.js

| Case | Rust |
| --- | --- |
| every built-in kind meets the contract | `contract::every_kind_meets_the_contract`, `only_sqlite_has_no_sample` |
| the built-in kinds between them use and leave out each optional function | not ported: the hooks of each kind are compared with Node's |
| the contract check refuses each kind of mistake; object calls; brokered; the doctor hook | `contract::the_check_refuses_each_kind_of_mistake` (what a type refuses is not repeated) |
| the opening line, the DOWN and UP texts and the session fields | UP texts: `node_list`; the rest: CASES.md of each part |
| the kinds that write session files | `across::the_session_files_with_nothing_open` |
| command gives a program | `across::command_gives_a_program_and_its_arguments` |
| secretFilesOf | `across::the_credential_files_of_every_kind_in_the_order_of_the_list` |
| the list holds the kinds in their fixed order | `list`, `node_list::the_recorded_list_is_the_list` |
| the sample inventory | the part inventory; the samples themselves: `node_list` |
| the lookups | `across::the_lookups_find_a_kind_by_each_of_its_names` |
| every kind takes block | `across::every_kind_takes_block_refuses_any_there_and_refuses_a_blocked_call` |

## The other tests that use the contract

`kinds-echo.test.js`: its contract check is `contract::echo_meets_the_contract_of_a_kind`; the rest runs the core,
which is wave 2. `kind-again.test.js` and `kind-live.test.js` check two kinds of the tests of the core: wave 2.

## Names, texts, tools, schemas, samples

`tests/node_list.rs` against `tests/data/list.json`, which `tests/data/make-list.mjs` records from
src/kinds/index.js.

## One inventory of every kind (`tests/inventory.rs`)

An entry of every kind of the list, one set of names and ports, through `check_common`, `validate`, `for_check` and
`decide`, with random entries and calls, against Node (`tests/data/make-inventory.mjs`). `for_check` is what
`ksproxy check` does before `decide`: it gives local the protected files and kafka the client programs. Nothing may be
allowed here and refused there; every other answer is the same, but for one: a mongodb call that is null
(`without_short`, open). Each kind has calls that are allowed and calls that are refused, and Node throws in none.

## What the hooks do

`every_kind_writes_the_hooks_that_the_kind_of_node_has` sees only that a function is written. What these do is held by
tests of their parts, each seen to fail with a fault planted:

| What | Test of the part |
| --- | --- |
| redis: the password is a secret | ksp-data `redis_kind`, `redis_random`, `redis_replay` |
| redis: `hidden_forms` | ksp-data `redis_kind`, `redis_replay` |
| redis: `tunnel_to` | ksp-data `redis_kind`, `redis_random`, `redis_replay` |
| ssh: `state` | ksp-ssh `open::a_target_opens_answers_and_closes_by_its_pid` |
| elasticsearch, rabbitmq: `hidden_now` | ksp-http `entries::elasticsearch_targets_as_node`, `rabbitmq_targets_as_node` |

## What main refuses since 0.26.0 (`tests/refused_by_node.rs`)

The four cases of 1fa4d19 and f84fb88. Their statements are in
 `tests/data/make-inventory.mjs` too.

## Tasks that a kind starts by itself (`tests/tasks.rs`)

Only the part ssh starts tasks. A panic in one is caught by tokio: the program lives, and the standard hook of Rust
writes `thread '...' panicked at FILE:LINE:COLUMN:` and the message to stderr. `ksproxy` sets no hook yet.

| Task | After a panic | Test |
| --- | --- | --- |
| `listener.rs`, accepts | the port is closed, `close()` never ends (open) | `a_listener_whose_stream_panics_still_closes` |
| `listener.rs`, joins one connection | by reading: its count stays, so `close()` does not end | none: no stream that panics can be made outside the part |
| `shared.rs`, one open | the connection stays busy, no open is tried again (open); `close_all()` ends | `an_open_that_panics_leaves_the_connections_usable` |
| `askpass.rs`, one question | its connection ends, the next login works | `a_question_that_panics_ends_its_connection_only` |
| the same | the question counts as open for good (open) | `a_question_that_panics_is_not_left_open` |
| `askpass.rs`, accepts | by reading: it calls nothing of another part | none |
| `error_lines.rs`, reads the lines of an ssh | by reading: the lines of that ssh stop; nothing waits for it | none: reached only through an ssh |
| `master.rs`, ends a given up open | by reading: its turn is dropped with it | none |
| `stream.rs`, watches one ssh | by reading: it calls nothing of another part | none |
