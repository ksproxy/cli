# The cases that wait for the node rust-node-session

The lines of the CASES.md of the four parts of the node that need more than one part, and the test of this crate that covers each. A test that needs Node is `#[ignore]`: `KSPROXY_NODE=/path/to/node cargo test -p ksp-session-tests -- --include-ignored`. The tests that run `ksproxy start` of Node are run as a user that is not root.

| Case | Covered by |
| --- | --- |
| broker-mcp-audit: a call too large to send never reaches start, so mcp refuses and audits it, once | `calls`: a_call_that_the_session_does_not_read |
| broker-mcp-audit: a session whose call socket is missing never sees the call, so mcp refuses and audits it | `calls`: a_session_that_stops |
| broker-mcp-audit: a 65th call while 64 run is dropped unread by start, so mcp refuses and audits it; every call is audited once | `calls`: a_call_that_the_session_does_not_read |
| broker-mcp-audit: a caller that leaves during a call of start does not end it: start writes its one entry, and mcp none | `calls`: a_client_that_leaves |
| broker-mcp-audit: a caller that leaves before start has read its call, or while the reviewer is asked, is audited by mcp | `calls`: a_client_that_leaves_a_session_that_does_not_answer |
| mcp-all: a stop waits neither for a call that start carries out nor for the reviewer | `calls`: a_client_that_leaves |
| mcp-all: a call that start carries out goes on there when the server stops | `calls`: a_client_that_leaves |
| listen: tools/list and tools/call through /p/shop/mcp reach shop's targets, /p/ops/mcp reaches only ops | `listen`: each_path_reaches_the_targets_of_its_project |

Both versions on one state folder (layer 3 of the plan):

| What one version wrote, the other reads | Covered by |
| --- | --- |
| the secret store, each way | `store`; many calls of both on one store: `crates/secrets/tests/both.rs` |
| the session folder, each way: `list_targets` and calls of a kind that needs no server | `session` |
| the log, followed and read, over rotations, each way | `log` |
| `token.json`, each way | `token` |
| a call over the call socket, from the `mcp` of one version to the session of the other | `socket` |
| the inventory files that `ksproxy init` wrote, also of a project, and the port forwards | `inventory` |

Parts together, with no case of the JavaScript tests of their own:

| What holds | Covered by |
| --- | --- |
| the end of each call that ran is in the log once the close of the call socket returns | `calls`: the_end_of_each_call_is_in_the_log_once_close_returns |
| a password of the store, of a target of the inventory, is in no answer and no file after a call over the socket | `secrets` |
