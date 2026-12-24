//! What the recorded answers do not reach: the parts of the kind contract, and `open`, which is async.

mod common;

use common::object;
use ksp_base::http::request::Request;
use ksp_base::stand_ins::{StandInFiles, StandInSsh};
use ksp_base::traits::{Kind, OpenCtx, TunnelWay};
use ksp_base::{Env, js};
use ksp_http::elasticsearch::{ELASTICSEARCH, fixed_refusals};
use ksp_http::http::Http;
use ksp_http::rabbitmq::RABBITMQ;
use std::sync::Arc;

fn the_contract(kind: &dyn Kind) {
    let names = kind.names();
    assert!(names.label.len() <= 4);
    assert_eq!(kind.definition()["name"], kind.tool().name);
    assert!(kind.tool_bullet().contains(kind.tool().name));
    assert!(kind.brokered() && kind.cut_hint().is_some());
    assert!(matches!(kind.tunnel_way(), TunnelWay::Streams));
    assert!(!kind.back_message().is_empty());
    for sample in kind.sample() {
        assert!(sample.contains_key("name") && sample.contains_key("allow"));
    }
}

async fn open(kind: &dyn Kind, target: &str, secrets: Env) -> Result<String, String> {
    let target = object(&js::parse(target).expect("JSON"));
    let env = Env::default();
    let (_send, stop) = tokio::sync::watch::channel(false);
    let ctx = OpenCtx {
        env: &env,
        session_dir: "/session",
        secret_files: &[],
        secret_files_problem: None,
        prepared: None,
        secrets: &secrets,
        stop,
        say: Arc::new(|_: &str, _: bool| {}),
        ssh: Arc::new(StandInSsh::default()),
        files: Arc::new(StandInFiles::default()),
        tunnel: None,
        login: None,
        on_refused: None,
        askpass: None,
        missing_secrets: None,
        reconnect: false,
        extra_ca_bundle: None,
        verbose: false,
        in_screen: false,
        checking: false,
    };
    match kind.open(&target, ctx).await {
        Ok(opened) => Ok(js::stringify(&opened.target.into())),
        Err(failed) => Err(failed.error),
    }
}

#[test]
fn the_http_kind_keeps_the_contract() {
    the_contract(&Http);
}

#[tokio::test]
async fn open_refuses_a_secret_that_cannot_be_sent_and_keeps_the_target_else() {
    let target = r#"{"name":"g","auth":{"bearerEnv":"T"}}"#;
    let secrets = |value: &str| Env::from_iter([("T".to_owned(), value.to_owned())]);
    let refused = open(&Http, target, secrets("a\r\nb")).await;
    assert_eq!(refused, Err("T holds a character that is not allowed".to_owned()));
    assert_eq!(open(&Http, target, secrets("abc")).await.as_deref(), Ok(target));
}

#[test]
fn the_elasticsearch_kind_keeps_the_contract() {
    the_contract(&ELASTICSEARCH);
}

#[test]
fn the_rabbitmq_kind_keeps_the_contract() {
    the_contract(&RABBITMQ);
}

#[tokio::test]
async fn open_of_a_service_kind_checks_its_auth() {
    let target = r#"{"name":"e","auth":{"apiKeyEnv":"K"}}"#;
    let secrets = |value: &str| Env::from_iter([("K".to_owned(), value.to_owned())]);
    let refused = open(&ELASTICSEARCH, target, secrets("a\nb")).await;
    assert_eq!(refused, Err("K holds a character that is not allowed".to_owned()));
    assert_eq!(
        open(&ELASTICSEARCH, target, secrets("abc")).await.as_deref(),
        Ok(target)
    );
}

#[test]
fn a_service_kind_places_no_words_and_compares_a_segment_decoded() {
    // Node has no wordPlaces for the two, so its rule tester answers "kind" for them.
    let input = js::parse(r#"{"method":"GET","path":"/_cat/indices"}"#).expect("JSON");
    for kind in [&ELASTICSEARCH, &RABBITMQ] {
        assert!(!kind.has_word_places());
        assert_eq!(kind.word_places(&input), None);
    }
    // A "%" that no reader lets through stays as it is written.
    let request = Request {
        method: "GET".into(),
        segments: vec!["%zz%5Fbulk".into(), "_%62ulk".into()],
        query: Vec::new(),
        body: None,
    };
    let refused: Vec<String> = fixed_refusals(&request).into_iter().map(|item| item.what).collect();
    assert_eq!(refused, ["_bulk"]);
}
