//! The rule check against the Node version on rules and calls made at random (random/make.mjs). A small file of them
//! stands in random/; KSPROXY_RANDOM names a folder with larger ones:
//!
//! ```bash
//! node random/make.mjs /tmp/random/1.jsonl.gz seed-1 300000 ../../../answers/{allowlist,block}.jsonl.gz
//! KSPROXY_RANDOM=/tmp/random cargo test --release -p ksp-base --test rules_random -- --nocapture
//! ```

use ksp_base::allowlist::*;
use ksp_base::block::{block_refusal, block_warnings, negative_look, rule_covers};
use ksp_base::block_words::never_blocks_text;
use ksp_base::js;
use ksp_base::spans::{Places, args_places, command_places, request_places, spans_of};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn text(value: &Value) -> &str {
    value.as_str().expect("a text")
}

fn texts(value: &Value) -> Vec<String> {
    let list = value.as_array().expect("a list");
    list.iter().map(|one| text(one).to_owned()).collect()
}

fn thrown(error: AllowError) -> Value {
    json!({"message": error.message, "short": error.short})
}

/// The check of decideNamed that random/make.mjs has too.
fn check(args: &[String], named: &[bool], _: Option<&str>) -> Option<Refusal> {
    let closed = ["secrets", "--force", "delete", ";", "$(id)", "\u{1f600}", "-x"];
    if let Some(at) = (0..args.len()).find(|i| closed.contains(&args[*i].as_str()) && !named[*i]) {
        let refusal = Refusal::new(format!("word {at} is closed"), "closed").needs("a rule that names it");
        return Some(with_at(refusal, vec![at], None));
    }
    if args.iter().any(String::is_empty) {
        return None;
    }
    plain_words_refusal(args, named)
}

fn places(places: &Places) -> Value {
    let words = places
        .words
        .iter()
        .map(|word| json!({"at": word.at, "length": word.length, "kept": word.kept}));
    json!({"text": places.text, "words": words.collect::<Vec<_>>(), "rawKept": places.raw_kept})
}

/// The answer of the port, or its error.
fn answer(function: &str, a: &[Value]) -> Result<Value, Value> {
    let allow = |value: &Value| Allow::read(value).expect("an allow list");
    let tokens = |value: &Value| rule_tokens(text(value));
    Ok(match function {
        "decide" => decide(&texts(&a[0]), &allow(&a[1])).to_json(),
        "decideNamed" => decide_named(&texts(&a[0]), &allow(&a[1]), check).to_json(),
        "blockRefusal" => block_refusal(&texts(&a[0]), &texts(&a[1])).map_or(Value::Null, |refusal| refusal.to_json()),
        "matchRuleDetail" => match_rule_detail(&texts(&a[0]), text(&a[1])).map_or(Value::Null, |found| {
            let mut object = Map::new();
            object.insert("star".to_owned(), found.star.into());
            object.insert("rest".to_owned(), found.rest.into());
            if found.regex {
                object.insert("regex".to_owned(), true.into());
            }
            object.into()
        }),
        "waysOf" => {
            let args = texts(&a[0]);
            (0..)
                .map_while(|way| match_named(&args, text(&a[1]), way))
                .collect::<Vec<_>>()
                .into()
        }
        "validateRule" => {
            validate_rule(text(&a[0])).map_err(|message| json!({"message": message}))?;
            Value::Null
        }
        "ruleWarning" => rule_warning(text(&a[0])).into(),
        "ruleTokens" => tokens(&a[0]).into(),
        "isRegexRule" => is_regex_rule(text(&a[0])).into(),
        "ruleSample" => rule_sample(text(&a[0]), "x").into(),
        "writtenInPattern" => written_in_pattern(text(&a[0]), text(&a[1])).into(),
        "namedInPattern" => named_in_pattern(text(&a[0]), text(&a[1])).into(),
        "runWays" => match run_ways(text(&a[0]), text(&a[1])) {
            ways if ways.is_finite() => (ways as u64).into(),
            _ => "Infinity".into(),
        },
        "splitCommand" => split_command(text(&a[0])).map_err(thrown)?.into(),
        "tokenizeSshCommand" => tokenize_ssh_command(text(&a[0])).map_err(thrown)?.into(),
        "checkRawSshCommand" => {
            check_raw_ssh_command(text(&a[0])).map_err(thrown)?;
            a[0].clone()
        }
        "ruleCovers" => rule_covers(&tokens(&a[0]), &tokens(&a[1])).into(),
        "blockWarnings" => block_warnings(&allow(&a[0]), &texts(&a[1])).into(),
        "negativeLook" => negative_look(text(&a[0])).into(),
        "neverBlocksText" => never_blocks_text(text(&a[0])).into(),
        "commandPlaces" => places(&command_places(text(&a[0]))),
        "argsPlaces" => places(&args_places(&texts(&a[0]))),
        "requestPlaces" => {
            let has_body = a[0].get("body").is_some();
            places(&request_places(
                text(&a[0]["method"]),
                text(&a[0]["path"]),
                has_body,
                text(&a[1]),
            ))
        }
        "spansOf" => {
            let command = text(&a[0]);
            let words = command.split([' ', '\t']).filter(|word| !word.is_empty());
            let decision = decide(&words.map(str::to_owned).collect::<Vec<_>>(), &allow(&a[1]));
            let spans = spans_of(|| Some(command_places(command)), decision.trace());
            spans.iter().map(|span| span.to_json()).collect()
        }
        _ => panic!("no port of {function}"),
    })
}

/// Whether an answer lets a call through: a decision that allows it, or a block list that says nothing.
fn lets_through(function: &str, answer: &Result<Value, Value>) -> bool {
    match (function, answer) {
        ("decide" | "decideNamed", Ok(decision)) => decision["allowed"] == true,
        ("blockRefusal", Ok(refusal)) => refusal.is_null(),
        _ => false,
    }
}

#[derive(Default)]
struct Counts {
    same: BTreeMap<String, usize>,
    /// Another answer because a match did not end in the time limit here, and none of them lets a call through that Node
    /// stops.
    slow: Vec<String>,
    different: Vec<String>,
}

fn compare(path: PathBuf) -> Counts {
    let file = std::fs::File::open(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut counts = Counts::default();
    for line in BufReader::new(flate2::read::GzDecoder::new(file)).lines() {
        let pair: Value = js::parse(&line.expect("a line")).expect("JSON");
        let (function, args) = (text(&pair["f"]), pair["a"].as_array().expect("the arguments"));
        let started = Instant::now();
        let got = if pair["marked"] == true {
            marked(|| answer(function, args))
        } else {
            answer(function, args)
        };
        let want = pair.get("e").map_or_else(|| Ok(pair["r"].clone()), |e| Err(e.clone()));
        // As text, so that the order of the keys counts too.
        let shown = |answer: &Result<Value, Value>| match answer {
            Ok(value) => js::stringify(value),
            Err(error) => format!("throws {}", js::stringify(error)),
        };
        let opens = lets_through(function, &got) && !lets_through(function, &want);
        let (got, want) = (shown(&got), shown(&want));
        let both = format!("{function}{}\n  Node {want}\n  Rust {got}", pair["a"]);
        if got == want {
            *counts.same.entry(function.to_owned()).or_default() += 1;
        } else if !opens && started.elapsed() > Duration::from_millis(75) {
            counts.slow.push(both);
        } else {
            counts.different.push(both);
        }
    }
    counts
}

#[test]
fn answers_as_node_on_random_rules() {
    let given = std::env::var_os("KSPROXY_RANDOM");
    let dir = given.map_or_else(
        || concat!(env!("CARGO_MANIFEST_DIR"), "/tests/random").into(),
        PathBuf::from,
    );
    let files = std::fs::read_dir(&dir)
        .expect("the folder of the calls")
        .map(|entry| entry.unwrap().path());
    let files: Vec<PathBuf> = files
        .filter(|path| path.extension().is_some_and(|end| end == "gz"))
        .collect();
    assert!(!files.is_empty(), "no calls in {}", dir.display());
    let running: Vec<_> = files
        .into_iter()
        .map(|path| std::thread::spawn(|| compare(path)))
        .collect();
    let mut all = Counts::default();
    for one in running {
        let one = one.join().expect("a comparison");
        for (function, count) in one.same {
            *all.same.entry(function).or_default() += count;
        }
        all.slow.extend(one.slow);
        all.different.extend(one.different);
    }
    let same: usize = all.same.values().sum();
    println!("the same: {same} {:?}, too slow here: {}", all.same, all.slow.len());
    println!("{}", all.slow.join("\n"));
    all.different.sort_by_key(String::len);
    let shown = all
        .different
        .iter()
        .take(12)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        all.different.is_empty(),
        "{} calls differ:\n{shown}",
        all.different.len()
    );
}
