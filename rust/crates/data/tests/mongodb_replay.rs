//! The calls that the JavaScript tests make to the mongodb kind (cases/record.sh mongodb), against what Node answered.
//! CASES.md names the JavaScript tests.

// Recorded on Linux, as the other replays.
#![cfg(target_os = "linux")]

mod common;
mod mongodb_calls;
mod replay_common;
use common::node_ran_out_of_time;
use mongodb_calls::call;

#[test]
fn the_calls_of_the_javascript_tests_answer_as_node() {
    replay_common::replay("mongodb", &call, &|function, args, got, _| {
        Some(match function {
            "decide" => node_ran_out_of_time(&args[0], &args[1], got),
            _ => got,
        })
    });
}
