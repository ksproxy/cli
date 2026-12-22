//! The words of a redis command against the Node version on calls made at random (random/words.mjs). A small file of
//! them stands in random/; KSPROXY_RANDOM names a folder with larger ones:
//!
//! ```bash
//! node tests/random/words.mjs /tmp/r/redis-words-1.jsonl seed-1 100000
//! KSPROXY_RANDOM=/tmp/r cargo test --release -p ksp-data --test redis_words_random -- --nocapture
//! ```

use ksp_base::js;
use ksp_data::redis::words;
use serde_json::{Value, json};

mod common;
use common::{flags, lines, random_files, text, texts};

fn refusal(found: Option<ksp_base::allowlist::Refusal>) -> Value {
    let Some(found) = found else { return Value::Null };
    let mut out = json!({ "reason": found.reason, "short": found.short });
    if let Some(needs) = found.needs {
        out["needs"] = needs.into();
    }
    out
}

#[test]
fn random_words_answer_as_node() {
    let mut count = 0;
    let mut wrong = Vec::new();
    for file in random_files("redis-words") {
        for line in lines(&file) {
            count += 1;
            let case = js::parse(&line).expect("JSON");
            let input = js::parse(text(&case["raw"])).expect("JSON");
            let mut got = vec![(
                "read",
                match words::read_command(&input) {
                    Ok(words) => json!({ "r": words }),
                    Err(e) => json!({ "e": { "message": e.message, "short": e.short } }),
                },
            )];
            if case.get("given").is_some() {
                let given = texts(&case["given"]);
                let normal = words::normalize_words(&given);
                let rule = text(&case["rule"]);
                let named = flags(&case["named"]);
                got.push(("refusal", refusal(words::command_refusal(&given, &normal, &named))));
                got.push(("plain", refusal(words::words_refusal(&given, &[]))));
                got.push(("words", json!(normal)));
                // Node 24 matches nothing with a group that has the flag i, ksp-base as Node 26 does (DIFFERENCES.md).
                if !(rule.contains("(?i:") || rule.contains("(?si:")) {
                    got.push((
                        "match",
                        (0..3)
                            .map(|way| json!(words::match_command_named(&normal, rule, way)))
                            .collect(),
                    ));
                }
                got.push(("needs", json!(words::regex_rule_needs(rule))));
                got.push(("small", words::regex_rule_case(rule).into()));
                got.push(("found", json!(words::regex_rule_word(rule))));
            }
            for (name, got) in got {
                if js::stringify(&got) != js::stringify(&case[name]) {
                    wrong.push(format!("{name}: {line}\n  Rust: {}", js::stringify(&got)));
                }
            }
        }
    }
    println!("{count} calls");
    assert!(
        wrong.is_empty(),
        "{} of {count} differ; the first:\n{}",
        wrong.len(),
        wrong.iter().take(5).cloned().collect::<Vec<_>>().join("\n")
    );
    assert!(count > 1000, "too few calls: {count}");
}
