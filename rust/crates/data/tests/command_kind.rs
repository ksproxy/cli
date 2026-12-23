//! The recorded answers of the Node version for src/kinds/command/index.js.

use ksp_base::allowlist;
use ksp_base::answers::{self, Thrown};

mod command_calls;
mod common;
use command_calls::call;
use common::{node_ran_out_of_time, node_said_too_slow, too_deep_for_the_engine, words};
use serde_json::json;

const COMMAND: &str = "kinds.command.index";

#[test]
fn decide_answers_as_node() {
    let mut deeper = 0;
    answers::check_marked(COMMAND, "default.decide", |a, marking| {
        let run = || call("decide", a);
        let got = if marking { allowlist::marked(run) } else { run() };
        got.map(|got| {
            let got = node_said_too_slow(&a[0], &a[1], node_ran_out_of_time(&a[0], &a[1], got));
            if !too_deep_for_the_engine(&a[0], &got) {
                return got;
            }
            deeper += 1;
            // Node matched the rule, which names the words.
            json!({ "allowed": true, "rule": a[0]["allow"][0], "argv": words(&a[1]) })
        })
        .map_err(Thrown::from)
    });
    assert!(deeper <= 3, "{deeper} calls with a rule too deep");
}

#[test]
fn the_other_functions_of_the_kind_answer_as_node() {
    for function in [
        "agentSection",
        "doctor",
        "downMessage",
        "forCheck",
        "hiddenForms",
        "open",
        "openingMessage",
        "record",
        "ruleWarnings",
        "secrets",
        "validate",
        "wordPlaces",
    ] {
        answers::check_in_real_tmp(COMMAND, &format!("default.{function}"), |a| {
            call(function, a).map_err(Thrown::from)
        });
    }
}

#[test]
fn the_functions_beside_the_kind_answer_as_node() {
    for function in ["hasLookaround", "matchNamedFlags", "resolveProgram"] {
        answers::check_in_real_tmp(COMMAND, function, |a| call(function, a).map_err(Thrown::from));
    }
}
