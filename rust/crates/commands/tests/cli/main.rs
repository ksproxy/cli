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
mod list;
mod other;
mod portforward;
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
