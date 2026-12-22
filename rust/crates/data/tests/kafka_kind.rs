//! The recorded answers of the Node version for src/kinds/kafka/index.js.

use ksp_base::allowlist;
use ksp_base::answers::{self, Thrown};

mod common;
mod kafka_calls;
use common::node_ran_out_of_time;
use kafka_calls::call;

const KAFKA: &str = "kinds.kafka.index";

#[test]
fn decide_answers_as_node() {
    answers::check_marked(KAFKA, "default.decide", |a, marking| {
        let run = || call("decide", a);
        let got = if marking { allowlist::marked(run) } else { run() };
        got.map(|got| node_ran_out_of_time(&a[0], &a[1], got))
            .map_err(Thrown::from)
    });
}

#[test]
fn the_other_functions_of_the_kind_answer_as_node() {
    for function in [
        "agentSection",
        "downMessage",
        "forCheck",
        "hiddenNow",
        "open",
        "openingMessage",
        "record",
        "ruleWarnings",
        "secretFiles",
        "secrets",
        "validate",
    ] {
        answers::check_in_real_tmp(KAFKA, &format!("default.{function}"), |a| {
            call(function, a).map_err(Thrown::from)
        });
    }
}
