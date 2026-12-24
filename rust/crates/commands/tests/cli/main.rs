//! The command line, from the JavaScript tests that run `main` of src/cli.js. CASES.md says which test covers what.

mod check;
mod common;
mod docs;
mod doctor;
mod expose;
mod expose_more;
mod expose_process;
mod expose_random;
mod expose_run;
mod golden;
// The stand-ins of other parts that the cases of kinds.rs need; they name each other from the root of this program.
#[path = "../../../start/tests/kinds2_support/auth.rs"]
mod auth;
#[path = "../../../mcpkind/tests/common/http.rs"]
mod http;
mod kinds;
mod list;
#[path = "../../../start/tests/support/live_kind.rs"]
mod live_kind;
#[path = "../../../mcpkind/tests/common/mcp.rs"]
mod mcp_http;
mod other;
mod own;
#[path = "../../../mcpkind/tests/common/owner.rs"]
#[allow(dead_code)]
mod owner;
mod portforward;
mod portforward_private;
// The one way of all tests to a port: below the system's range, claimed across test programs.
#[path = "../../../start/tests/support/ports.rs"]
mod ports;
mod project;
mod random;
mod review;
mod secrets;
mod show;
mod start;
mod validate;
mod vault;
mod words;
