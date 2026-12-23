//! The recorded answers of the Node version for src/kinds/redis/index.js.

use ksp_base::allowlist;
use ksp_base::answers::{self, Thrown};
use ksp_data::redis;
use serde_json::json;

mod common;
mod redis_calls;
use common::{node_ran_out_of_time, text};
use redis_calls::call;

const REDIS: &str = "kinds.redis.index";

#[test]
fn decide_answers_as_node() {
    answers::check_marked(REDIS, "default.decide", |a, marking| {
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
        "hiddenForms",
        "open",
        "openingMessage",
        "record",
        "ruleWarnings",
        "secrets",
        "tunnelChecksCertificate",
        "tunnelTo",
        "userForms",
        "validate",
        "valueProblem",
    ] {
        answers::check_in_real_tmp(REDIS, &format!("default.{function}"), |a| {
            call(function, a).map_err(Thrown::from)
        });
    }
}

#[test]
fn a_host_name_is_checked_as_node() {
    answers::check_in_real_tmp(REDIS, "checkHostName", |a| {
        let host = redis::check_host_name(a.first(), text(&a[1])).map_err(|e| e.0)?;
        Ok(json!(host))
    });
}
