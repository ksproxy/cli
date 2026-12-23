//! Random inputs with what Node answers (random/*.mjs), text for text. KSP_RANDOM names another file, of a larger run.

use ksp_base::js;
use ksp_inventory::portforward::{cluster_to, hide_route};
use ksp_inventory::raw_inventory::{forward_items, raw_items};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader};

fn lines(default: &str, variable: &str) -> impl Iterator<Item = Value> {
    let own = format!("{}/tests/random/{default}", env!("CARGO_MANIFEST_DIR"));
    let path = std::env::var(variable).unwrap_or(own);
    let file = std::fs::File::open(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
    let lines = BufReader::new(flate2::read::MultiGzDecoder::new(file)).lines();
    lines.map(|line| js::parse(&line.expect("a line")).expect("JSON"))
}

#[test]
fn texts_answer_as_node() {
    let mut count = 0;
    for line in lines("texts.jsonl.gz", "KSP_RANDOM_TEXTS") {
        let input = &line["a"];
        let text = input.as_str().unwrap_or_default();
        let key = line["k"].as_str().unwrap_or_default();
        let got = match line["f"].as_str() {
            Some("rawItems") => json!({"r": raw_items(input, key)}),
            Some("forwardItems") => json!({"r": forward_items(input, key)}),
            Some("clusterTo") => match cluster_to(input) {
                Ok(place) => json!({"r": place.to_object()}),
                Err(error) => json!({"e": error}),
            },
            _ => json!({"r": hide_route(text)}),
        };
        let (key, want) = line.get("r").map_or(("e", &line["e"]), |r| ("r", r));
        assert_eq!(js::stringify(&got[key]), js::stringify(want), "{}", line["a"]);
        count += 1;
    }
    assert!(count >= 12000, "{count}");
}
