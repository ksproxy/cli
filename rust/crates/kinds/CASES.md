# The list of all kinds: what is checked, and by what

`ksp_kinds::all()` is `KINDS` of src/kinds/index.js: all 14 kinds.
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

`tests/hook_answers.rs` replays the recorded answers of Node for each hook through `all()`. Not replayed: a call where
Node throws (the trait has no error form), `ports` of entries that are not numbers, and `record` and `count` where they
need what `open` holds (ksp-kube `answers`, ksp-mcpkind `kind`). `decide`, `validate` and `for_check` are held by
`inventory`; `command`, `prepare`, `open`, `doctor` and `perform` by the parts.

## One inventory of every kind (`tests/inventory.rs`)

An entry of every kind of the list, one set of names and ports, through `check_common`, `validate`, `for_check` and
`decide`, with random entries and calls, against Node (`tests/data/make-inventory.mjs`). `for_check` is what
`ksproxy check` does before `decide`: it gives local the protected files and kafka the client programs. Nothing may be
allowed here and refused there; every other answer is the same, but for one: a mongodb call that is null
(`without_short`, DIFFERENCES.md). Each kind has calls that are allowed and calls that are refused, and Node throws in none.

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

The parts ssh, kube and mcpkind start tasks. A panic in one is caught by tokio: the program lives, and the standard
hook of Rust writes `thread '...' panicked at FILE:LINE:COLUMN:` and the message to stderr. `ksproxy` sets no hook yet.
Where Node catches what the same function throws, the Rust code catches its panic.

| Task | After a panic | Test |
| --- | --- | --- |
| ssh `listener.rs`, accepts | the port closes, `close()` ends | `a_listener_whose_stream_panics_still_closes` |
| ssh `shared.rs`, one open | the next open tries again | `an_open_that_panics_leaves_the_connections_usable` |
| ssh `askpass.rs`, one question | it costs its call only | `a_question_that_panics_ends_its_connection_only`, `..._is_not_left_open` |
| kube `pod_stream.rs`, connects | the stream ends with "the proxy does not answer" | `a_pod_stream_that_panics_says_that_it_failed` |
| kube `routes.rs`, closes a proxy | the other clusters are closed, and no earlier open is told again | ksp-kube `routes::a_close_that_panics_...` |
| mcpkind, a report (`on_activity`) | nothing changes | `a_server_whose_report_panics_is_still_heard`, ksp-mcpkind `..._report_that_panics_...` |
| mcpkind `client/http.rs`, renews a session | the next request renews again | ksp-mcpkind `http_client::a_renewal_that_panics_leaves_the_next_request_to_renew_again` |
| mcpkind `client/http.rs`, answers a request of the server | its place is given back | ksp-mcpkind `http_client::an_answer_that_panics_gives_its_place_back` |

Read in the source, with no test here:

| Task | After a panic |
| --- | --- |
| kube `cluster.rs` and `forward.rs`, close an ssh of a dropped handle | the ssh may stay running |
| kube `pod_stream.rs`, copies both ways after the connect | the stream may end with no reason |

The other tasks: by reading, nothing waits on them and nothing is left that another call needs.

The random files of the crates of the kinds were made with 0.26.0, except those that a script or a CASES.md says were made anew. On 2026-12-23 fresh runs of 0.28.0 were compared too, with no difference: about 100,000 rows of each generator, and of those of ssh as many as their committed files hold.

## test/spans-corpus.test.js

The seven cases are the seven tests of `tests/spans_corpus.rs`, over the 14,502 calls of the corpus, which `tests/data/make-spans-corpus.mjs` writes. One call differs as DIFFERENCES.md says (a match may take 400 ms, in Node 100 ms) and is compared in the words of Node.
