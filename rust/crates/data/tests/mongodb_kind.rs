//! The recorded answers of the Node version for src/kinds/mongodb/document.js and index.js.

use ksp_base::allowlist;
use ksp_base::answers::{self, Thrown};

mod common;
mod mongodb_calls;
mod mongodb_document;
use common::node_ran_out_of_time;
use mongodb_calls::call;
use mongodb_document::document_call;

const INDEX: &str = "kinds.mongodb.index";

#[test]
fn the_document_reader_answers_as_node() {
    for function in [
        "boundCommand",
        "closedRefusal",
        "judgeCommand",
        "passwordParts",
        "readCommand",
        "serviceAddress",
        "throughTunnel",
        "uriPieces",
    ] {
        answers::check("kinds.mongodb.document", function, |a| document_call(function, a));
    }
}

#[test]
fn decide_answers_as_node() {
    answers::check_marked(INDEX, "default.decide", |a, marking| {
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
        "checkInput",
        "downMessage",
        "hiddenForms",
        "openingMessage",
        "record",
        "ruleWarnings",
        "secrets",
        "tool.auditedDetail",
        "tool.detailText",
        "tunnelTo",
        "validate",
        "valueProblem",
    ] {
        answers::check_in_real_tmp(INDEX, &format!("default.{function}"), |a| {
            call(function, a).map_err(Thrown::from)
        });
    }
}
