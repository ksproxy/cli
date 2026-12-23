//! The `http` kind against the recorded answers of Node.

mod common;

use common::{check_around_address, check_texts, check_validate, object, recorded};
use ksp_base::js;
use ksp_base::traits::Kind;
use ksp_http::http::Http;

const MODULE: &str = "kinds.http.index";

#[test]
fn the_texts_and_decisions_answer_as_node() {
    check_texts(&Http, MODULE);
}

#[test]
fn the_functions_that_show_an_address_answer_as_node_around_it() {
    check_around_address(&Http, MODULE, "baseUrl");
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
fn validate_answers_as_node_up_to_the_address() {
    let (compared, waits) = check_validate(&Http, MODULE, &|entry, href, place, ctx| {
        Http.validate_after_address(entry, href, place, ctx)
    });
    assert_eq!(compared + waits, recorded(MODULE, "default.validate").len());
    assert!(compared > 0);
    println!("validate: {compared} compared, {waits} wait");
}
