//! Each inventory that the JavaScript tests give (cases/record.sh), and inventories with one random change
//! (cases/mutate.mjs), against what Node answers, text for text. KSP_RANDOM_FILES names a larger run of make.mjs.

mod common;

use common::{Recorded, kinds, lines, outcome, url_check};
use ksp_base::js;
use ksp_inventory::inventory::{load_inventory_with, sample_inventory};
use serde_json::{Value, json};
use std::sync::{Arc, PoisonError};

// What Node takes and `js::parse` refuses (DIFFERENCES.md): a number that no f64 holds, and 128 levels.
fn beyond_the_parser(text: &str) -> bool {
    let mut deepest = 0_i32;
    let mut depth = 0_i32;
    for c in text.chars() {
        match c {
            '[' | '{' => depth += 1,
            ']' | '}' => depth -= 1,
            _ => {}
        }
        deepest = deepest.max(depth);
    }
    let huge = |word: &str| word.parse::<f64>().is_ok_and(f64::is_infinite);
    let number = |c: char| !(c.is_ascii_digit() || "+-.eE".contains(c));
    deepest >= 128 || text.split(number).any(huge) || text.contains("\\ud8")
}

// Runs every case of the file and gives how many there were, and how many Rust refused as no valid JSON.
fn compare(path: &str) -> (usize, usize) {
    let recorded = Arc::new(Recorded::default());
    let mut lines = lines(path);
    let attrs = lines.next().expect("the kinds")["attrs"].clone();
    let kinds = kinds(&attrs, &recorded);
    let folder = std::env::temp_dir().join(format!("ksp-replay-{}-{}", std::process::id(), path.len()));
    std::fs::create_dir_all(&folder).expect("a folder");
    let file = folder.join("inventory.json");
    let file = file.to_str().expect("a path");
    let (mut count, mut stricter, mut wrong) = (0, 0, Vec::new());
    for line in lines {
        count += 1;
        let text = line["text"].as_str().expect("a text");
        std::fs::write(file, text).expect("written");
        recorded.load(&line["kinds"]);
        let url = url_check(&line["urls"]);
        let got = match load_inventory_with(file, "ksproxy init", &kinds, &url) {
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
