//! The `http` kind against the recorded answers of Node.

mod common;

use common::{check_address, check_texts, check_validate, object};
use ksp_base::js;
use ksp_base::traits::Kind;
use ksp_http::http::Http;

const MODULE: &str = "kinds.http.index";

#[test]
fn the_texts_and_decisions_answer_as_node() {
    check_texts(&Http, MODULE);
}

#[test]
fn the_functions_about_the_address_answer_as_node() {
    check_address(&Http, MODULE);
}

#[test]
fn down_message_and_word_places_answer_as_node() {
    ksp_base::answers::check(MODULE, "default.downMessage", |_| {
        Ok(Http
            .down_message(
                &object(&js::parse("{}").unwrap()),
                "down",
                &common::opened(Default::default()),
            )
            .into())
    });
    ksp_base::answers::check(MODULE, "default.wordPlaces", |a| {
        let Some(places) = Http.word_places(&a[0]) else {
            return Ok(serde_json::Value::Null);
        };
        let words: Vec<_> = places
            .words
            .iter()
            .map(|w| serde_json::json!({ "at": w.at, "length": w.length, "kept": w.kept }))
            .collect();
        Ok(serde_json::json!({ "text": places.text, "words": words, "rawKept": places.raw_kept }))
    });
}

#[test]
fn validate_answers_as_node() {
    check_validate(&Http, MODULE);
}
