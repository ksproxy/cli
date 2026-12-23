//! The names, texts, order, tools, schemas and samples of the list against those of Node: tests/data/list.json, which
//! tests/data/make-list.mjs records from src/kinds/index.js.

mod common;
use common::{KEYS, OPEN, full};

use std::collections::BTreeSet;

use ksp_base::traits::{Detail, Kind, TunnelWay, cli_name};
use ksp_base::{Object, js};
use serde_json::{Map, Value, json};

fn recorded() -> Vec<Value> {
    let list = js::parse(include_str!("data/list.json")).expect("JSON");
    list.as_array().expect("a list").clone()
}

/// `value` as Node writes it: the order of the keys counts.
fn same(got: Value, node: &Value, what: &str) {
    assert_eq!(js::stringify(&got), js::stringify(node), "{what}");
}

fn names(kind: &dyn Kind) -> Value {
    let n = kind.names();
    let mut out = Map::new();
    out.insert("key".into(), n.key.into());
    if let Some(flag) = n.flag {
        out.insert("flag".into(), flag.into());
    }
    out.insert("label".into(), n.label.into());
    out.insert("word".into(), n.word.into());
    out.insert("noun".into(), n.noun.into());
    out.insert("countNoun".into(), n.count_noun.into());
    out.into()
}

/// The fields of `tool` that a stand-in has too.
fn tool_names(kind: &dyn Kind) -> Map<String, Value> {
    let tool = kind.tool();
    let mut out = Map::new();
    out.insert("name".into(), tool.name.into());
    out.insert("nameKey".into(), tool.name_key.into());
    out.insert("detailKey".into(), tool.detail_key.into());
    out.insert("detailIsArray".into(), matches!(tool.detail, Detail::Words).into());
    if matches!(tool.detail, Detail::Object) {
        out.insert("detailShape".into(), "object".into());
    }
    out
}

fn texts(kind: &dyn Kind) -> Value {
    let mut out = Map::new();
    out.insert("toolBullet".into(), kind.tool_bullet().into());
    out.insert("backMessage".into(), kind.back_message().into());
    if let Some(hint) = kind.cut_hint() {
        out.insert("cutHint".into(), hint.into());
    }
    if let Some(close) = kind.close_limit() {
        out.insert("closeLimit".into(), close.name.into());
        out.insert(
            "closeMs".into(),
            u64::try_from(close.limit.as_millis()).expect("ms").into(),
        );
    }
    if kind.brokered() {
        out.insert("brokered".into(), true.into());
    }
    match kind.tunnel_way() {
        TunnelWay::Listener => _ = out.insert("tunnelListener".into(), true.into()),
        TunnelWay::Runs => _ = out.insert("tunnelRuns".into(), true.into()),
        TunnelWay::None | TunnelWay::Streams => {}
    }
    out.into()
}

fn entries(list: Vec<Object>) -> Value {
    list.into_iter().map(Value::Object).collect()
}

/// The list itself: the same kinds, in the same order.
#[test]
fn the_recorded_list_is_the_list() {
    let keys: Vec<Value> = recorded().iter().map(|kind| kind["names"]["key"].clone()).collect();
    assert_eq!(keys, KEYS);
}

#[test]
fn every_kind_has_the_names_and_the_tool_of_node() {
    for (kind, node) in full().iter().zip(recorded()) {
        let key = kind.names().key;
        same(names(kind), &node["names"], key);
        assert_eq!(cli_name(kind), node["cliName"], "{key}");
        let mut tool = node["tool"].as_object().expect("a tool").clone();
        tool.retain(|field, _| field != "listed" && field != "definition");
        same(tool_names(kind).into(), &tool.into(), key);
    }
}

#[test]
fn the_texts_schemas_and_samples_of_every_kind_are_those_of_node() {
    let real = ksp_kinds::all();
    for node in recorded() {
        let key = node["names"]["key"].as_str().expect("a key");
        let Some(kind) = real.by_key(key) else {
            assert!(OPEN.contains(&key), "{key} is missing");
            continue;
        };
        same(texts(kind), &node["texts"], key);
        let mut tool = tool_names(kind);
        if !kind.listed() {
            tool.insert("listed".into(), false.into());
        }
        tool.insert("definition".into(), kind.definition());
        same(tool.into(), &node["tool"], key);
        same(entries(kind.sample()), &node["sample"], key);
        let free = node["freeSample"].as_array();
        for row in free.into_iter().flatten() {
            let taken: BTreeSet<u16> = row[0]
                .as_array()
                .expect("ports")
                .iter()
                .map(|port| u16::try_from(port.as_u64().expect("a port")).expect("a port"))
                .collect();
            let got = entries(kind.free_sample(&taken).expect("free_sample"));
            same(got, &row[1], key);
        }
        if free.is_none() {
            assert!(kind.free_sample(&BTreeSet::new()).is_none(), "{key}: free_sample");
        }
        same(json!(kind.ports(&kind.sample())), &node["ports"], key);
        same(json!(kind.secret_files(&kind.sample())), &node["secretFiles"], key);
    }
}
