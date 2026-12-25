//! Each inventory that the JavaScript tests give (cases/record.sh), and inventories with one random change
//! (cases/mutate.mjs), against what Node answers, text for text. KSP_RANDOM_FILES names a larger run of make.mjs.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

mod common;

use common::{Recorded, beyond_the_parser, kinds, lines, outcome};
use ksp_base::js;
use ksp_inventory::inventory::{load_inventory, sample_inventory, validate_inventory};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
use std::sync::{Arc, PoisonError};

// Runs every case of the file and gives how many there were, and how many Rust refused as no valid JSON.
fn compare(path: &str) -> (usize, usize) {
    let recorded = Arc::new(Recorded::default());
    let mut lines = lines(path);
    let attrs = lines.next().expect("the kinds")["attrs"].clone();
    let kinds = kinds(&attrs, &recorded);
    let folder = std::env::temp_dir().join(format!("ksp-replay-{}-{}", tmp_names::tag(), path.len()));
    std::fs::create_dir_all(&folder).expect("a folder");
    let file = folder.join("inventory.json");
    let file = file.to_str().expect("a path");
    let (mut count, mut stricter, mut wrong) = (0, 0, Vec::new());
    for line in lines {
        count += 1;
        if line.is_null() {
            stricter += 1;
            continue;
        }
        let text = line["text"].as_str().expect("a text");
        std::fs::write(file, text).expect("written");
        recorded.load(&line["kinds"]);
        let got = match load_inventory(file, "ksproxy init", &kinds) {
            Ok(inventory) => outcome(&inventory, &kinds),
            Err(error) => json!({"error": error.0.replace(file, "@F")}),
        };
        let unknown = recorded.unknown.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let got = js::stringify(&got);
        let want = line["out"].as_str().expect("an outcome");
        if got == want && unknown.is_empty() {
            continue;
        }
        // Where Node finds no valid JSON either, the texts and places must be the same.
        let no_json = r#"{"error":"inventory @F is not valid JSON"#;
        if got.starts_with(no_json) && !want.starts_with(no_json) && beyond_the_parser(text) {
            stricter += 1;
            continue;
        }
        wrong.push(format!(
            "{}\n  text: {text:.600}\n  Node: {want:.600}\n  Rust: {got:.600}\n  unknown: {:.600}",
            js::stringify(line.get("from").unwrap_or(&Value::Null)),
            unknown.join(" | ")
        ));
    }
    std::fs::remove_dir_all(&folder).ok();
    assert!(
        wrong.is_empty(),
        "{} of {count} differ; the first:\n{}",
        wrong.len(),
        wrong.iter().take(5).cloned().collect::<Vec<_>>().join("\n")
    );
    (count, stricter)
}

fn own(name: &str) -> String {
    format!("{}/tests/cases/{name}", env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn the_inventories_of_the_javascript_tests_answer_as_node() {
    let (count, stricter) = compare(&own("cases.jsonl.gz"));
    println!("{count} inventories, {stricter} beyond the parser");
    assert!(count > 5000, "{count}");
}

#[test]
fn inventories_with_a_random_change_answer_as_node() {
    let large = std::env::var("KSP_RANDOM_FILES").ok();
    let files: Vec<String> = large.as_deref().map_or_else(
        || vec![own("random.jsonl.gz")],
        |list| list.split(',').map(str::to_owned).collect(),
    );
    let (mut count, mut stricter) = (0, 0);
    for file in &files {
        let (cases, beyond) = compare(file);
        count += cases;
        stricter += beyond;
    }
    println!("{count} inventories, {stricter} beyond the parser");
    assert!(count >= 1000, "{count}");
}

#[test]
fn inventories_for_single_steps_answer_as_node() {
    let (count, stricter) = compare(&own("targeted.jsonl.gz"));
    assert!(count >= 10 && stricter == 0, "{count} {stricter}");
}

#[test]
fn the_sample_of_init_is_that_of_node() {
    let recorded = Arc::new(Recorded::default());
    let header = lines(&own("cases.jsonl.gz")).next().expect("the kinds");
    let kinds = kinds(&header["attrs"], &recorded);
    let samples = header["samples"].as_array().expect("the samples");
    assert_eq!(samples.len(), 3);
    for sample in samples {
        recorded.load(&sample["kinds"]);
        let taken = sample["taken"].as_array().into_iter().flatten();
        let taken = taken.filter_map(|port| port.as_u64().and_then(|port| u16::try_from(port).ok()));
        let made = sample_inventory(&kinds, &taken.collect());
        assert_eq!(js::stringify(&made.into()), sample["out"].as_str().expect("the text"));
        let unknown = recorded.unknown.lock().unwrap_or_else(PoisonError::into_inner).clone();
        assert!(unknown.is_empty(), "{unknown:?}");
    }
}

/// The `validateInventory` calls of rust/answers/, which `tests/answers.rs` cannot make: the kinds are not in this part.
/// `cases/make.mjs answers` wrote down what they answer, call by call, after it saw that Node still answers the same.
#[test]
fn the_recorded_answers_of_validate() {
    let folder = env!("CARGO_MANIFEST_DIR");
    let recorded_answers = lines(&format!("{folder}/../../answers/inventory.jsonl.gz"));
    let recorded_answers: Vec<Value> = recorded_answers
        .filter(|line| line["f"] == "validateInventory")
        .collect();
    let file = std::fs::File::open(own("answers.jsonl.gz")).expect("the calls of the kinds");
    let mut sides = BufReader::new(flate2::read::MultiGzDecoder::new(file))
        .lines()
        .map(|line| line.expect("a line"));
    let home = ksp_base::paths::home_dir().expect("a home folder");
    let recorded = Arc::new(Recorded::default());
    let header = js::parse(&sides.next().expect("the kinds")).expect("JSON");
    let kinds = kinds(&header["attrs"], &recorded);
    let sides: Vec<String> = sides.collect();
    assert_eq!(sides.len(), recorded_answers.len(), "run cases/make.mjs answers again");
    let (mut compared, mut skipped) = (0, 0);
    for (side, answer) in sides.iter().zip(&recorded_answers) {
        let here = js::parse(&side.replace("@@HOME@@", &home)).expect("JSON");
        if here["skip"].is_string() {
            assert_eq!(here["skip"], "JSON cannot hold the input");
            skipped += 1;
            continue;
        }
        compared += 1;
        let want = match answer.get("r") {
            Some(result) => json!({"r": result}),
            None => json!({"e": answer["e"]["message"]}),
        };
        let as_recorded = js::parse(&side.replace("@@HOME@@", "/home/me")).expect("JSON");
        assert_eq!(
            as_recorded["out"],
            js::stringify(&want),
            "run cases/make.mjs answers again"
        );
        recorded.load(&here["kinds"]);
        let got = match validate_inventory(&answer["a"][0], &kinds) {
            Ok(inventory) => json!({"r": inventory.targets()}),
            Err(error) => json!({"e": error.0}),
        };
        let unknown = recorded.unknown.lock().unwrap_or_else(PoisonError::into_inner).clone();
        assert!(unknown.is_empty(), "{unknown:?}");
        assert_eq!(here["out"], js::stringify(&got), "{}", answer["a"]);
    }
    assert!(compared > 4700 && skipped < 110, "{compared} {skipped}");
}
