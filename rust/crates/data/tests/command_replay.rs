//! The calls that the JavaScript tests make to the command kind (cases/record.sh command), against what Node answered.
//! CASES.md names the JavaScript tests.

// Recorded on Linux: another system resolves the folders, and compares their names, in its own way.
#![cfg(target_os = "linux")]

mod command_calls;
mod common;
mod replay_common;
use command_calls::call;
use common::{node_ran_out_of_time, node_said_too_slow, too_deep_for_the_engine};

#[test]
fn the_calls_of_the_javascript_tests_answer_as_node() {
    replay_common::replay("command", &call, &|function, args, got, want| {
        if function != "decide" {
            return Some(got);
        }
        // One JavaScript test turns the clock forward, so that the time guard of the naming fires: no clock is turned
        // here.
        if args[1] == "x -w -v" && want.is_some_and(|want| want["short"] == "regex rule too slow") {
            assert!(got["allowed"] == true, "{got}");
            return None;
        }
        let got = node_ran_out_of_time(&args[0], &args[1], got);
        let got = node_said_too_slow(&args[0], &args[1], got);
        // A rule that the engine here refuses: the call is refused (DIFFERENCES.md).
        if too_deep_for_the_engine(&args[0], &got) {
            return Some(want.cloned().unwrap_or(got));
        }
        Some(got)
    });
}
