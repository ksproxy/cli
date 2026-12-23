//! The kinds `elasticsearch` and `rabbitmq`, and what they share, against the recorded answers of Node.

mod common;

use common::{check_around_address, check_texts, check_validate, object, request, texts};
use ksp_base::answers;
use ksp_base::http::rule::Split;
use ksp_base::js;
use ksp_base::traits::Kind;
use ksp_http::service::{FixedItem, Service, first_refusal};
use ksp_http::{elasticsearch, rabbitmq};
use serde_json::{Value, json};

fn item_json(item: &FixedItem) -> Value {
    let mut out = json!({ "what": item.what, "short": item.short, "words": item.words });
    if let Some(key) = &item.key {
        out["key"] = key.as_str().into();
    }
    if let Some(query) = &item.query {
        out["query"] = query.as_str().into();
    }
    if item.closed {
        out["closed"] = true.into();
    }
    out
}

fn item(value: &Value) -> FixedItem {
    let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
    FixedItem {
        what: text("what").unwrap_or_default(),
        short: text("short").unwrap_or_default(),
        words: value["words"]
            .as_array()
            .map(|w| w.iter().filter_map(|n| Some(n.as_u64()? as usize)).collect())
            .unwrap_or_default(),
        key: text("key"),
        query: text("query"),
        closed: value["closed"] == true,
    }
}

fn check_kind(kind: &Service, module: &str, fixed: fn(&ksp_base::http::request::Request) -> Vec<FixedItem>) {
    check_texts(kind, module);
    check_around_address(kind, module, "url");
    let (compared, waits) = check_validate(kind, module, &|entry, href, place, ctx| {
        kind.validate_after_address(entry, href, place, ctx)
    });
    println!("{module}: validate: {compared} compared, {waits} wait");
    assert!(compared > 0);
    answers::check(module, "fixedRefusals", |a| {
        Ok(fixed(&request(&a[0])).iter().map(item_json).collect::<Vec<_>>().into())
    });
}

#[test]
fn elasticsearch_answers_as_node() {
    check_kind(
        &elasticsearch::ELASTICSEARCH,
        "kinds.elasticsearch.index",
        elasticsearch::fixed_refusals,
    );
}

#[test]
fn rabbitmq_answers_as_node() {
    check_kind(&rabbitmq::RABBITMQ, "kinds.rabbitmq.index", rabbitmq::fixed_refusals);
}

#[test]
fn down_messages_answer_as_node() {
    let module = "kinds.elasticsearch.index";
    answers::check(module, "default.downMessage", |_| {
        let empty = object(&js::parse("{}").unwrap());
        let opened = common::opened(empty.clone());
        let kind = &elasticsearch::ELASTICSEARCH;
        Ok(kind.down_message(&empty, "down", &opened).into())
    });
}

#[test]
fn the_shared_functions_answer_as_node() {
    let module = "kinds.engines.http-service";
    answers::check(module, "fixedItem", |a| {
        let words: Vec<usize> = a[2]
            .as_array()
            .ok_or("no list")?
            .iter()
            .filter_map(|n| Some(n.as_u64()? as usize))
            .collect();
        let item = FixedItem::new(a[0].as_str().ok_or("what")?, a[1].as_str().ok_or("short")?, &words);
        Ok(item_json(&item))
    });
    answers::check(module, "firstRefusal", |a| {
        let items: Vec<FixedItem> = a[0].as_array().ok_or("no items")?.iter().map(item).collect();
        let named: Vec<bool> = a
            .get(2)
            .and_then(Value::as_array)
            .map_or_else(Vec::new, |n| n.iter().map(|b| *b == true).collect());
        let endings = a.get(3).map(|e| Split {
            words: Vec::new(),
            body: false,
            keys: texts(&e["keys"]),
            queries: texts(&e["queries"]),
        });
        let refusal = first_refusal(&items, a[1].as_str().ok_or("word")?, &named, endings.as_ref());
        Ok(refusal.map_or(Value::Null, |checked| {
            let mut out = json!({ "reason": checked.refusal.reason, "short": checked.refusal.short });
            if let Some(what) = checked.what {
                out["what"] = what.into();
            }
            out
        }))
    });
}
