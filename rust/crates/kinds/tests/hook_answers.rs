//! What the hooks of each kind answer, through `all()`: the recorded answers of Node (rust/answers), each compared as
//! written text. The answers of `decide` and `validate` are held by `inventory` and by the parts.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader};

use ksp_base::traits::{Decided, Kind, Opened, RecordCtx};
use ksp_base::{Env, Object, allowlist, answers, js};
use serde_json::{Value, json};

/// The hooks that are replayed here, by their names in the JavaScript. `every_hook_of_every_kind_answers_as_node` asks
/// for each one that a kind writes and that is recorded.
const HOOKS: [&str; 30] = [
    "agentSection",
    "checkInput",
    "count",
    "downMessage",
    "hiddenForms",
    "hiddenNow",
    "listFields",
    "notForReview",
    "openingMessage",
    "passwordWay",
    "ports",
    "reviewServerCheck",
    "ruleWarnings",
    "scrubDirs",
    "scrubText",
    "secretFiles",
    "secrets",
    "shownSecrets",
    "sshMayAsk",
    "tool.auditedDetail",
    "tool.detailText",
    "tunnelProblem",
    "tunnelTo",
    "valueProblem",
    "wordsNotForReview",
    "checkExtra",
    "freeSample",
    "record",
    "sessionFiles",
    "wordPlaces",
];

/// Lists whose order is that of an object in Node and by name in `Env`.
const ANY_ORDER: [&str; 1] = ["hiddenForms"];

fn object(value: &Value) -> Option<Object> {
    value.as_object().cloned()
}

fn objects(value: &Value) -> Option<Vec<Object>> {
    value.as_array()?.iter().map(object).collect()
}

fn words(value: &Value) -> Option<Vec<String>> {
    value
        .as_array()?
        .iter()
        .map(|word| word.as_str().map(str::to_owned))
        .collect()
}

fn env(value: &Value) -> Option<Env> {
    let map: BTreeMap<String, String> = value
        .as_object()?
        .iter()
        .map(|(name, value)| value.as_str().map(|value| (name.clone(), value.to_owned())))
        .collect::<Option<_>>()?;
    Some(map.into())
}

/// The recording writes `undefined` as `{"$":"undefined"}`: left out, as JSON of Node leaves it out.
fn defined(value: &Value) -> Value {
    let undefined = |v: &Value| {
        v.as_object()
            .is_some_and(|o| o.len() == 1 && o.get("$") == Some(&json!("undefined")))
    };
    match value {
        Value::Array(list) => list.iter().filter(|v| !undefined(v)).map(defined).collect(),
        Value::Object(map) => {
            let kept = map.iter().filter(|(_, v)| !undefined(v));
            Value::Object(kept.map(|(k, v)| (k.clone(), defined(v))).collect())
        }
        other => other.clone(),
    }
}

/// A target as the session holds it open: the recorded `{ kind?, target, ...extras }`.
fn open_target(value: &Value) -> Option<Opened> {
    let mut extras = object(value)?;
    let target = object(&extras.shift_remove("target")?)?;
    extras.shift_remove("kind");
    Some(Opened {
        target,
        extras,
        ..Opened::default()
    })
}

/// The answer of the hook for the recorded arguments; None where they cannot be given through the trait.
fn answer(kind: &dyn Kind, hook: &str, a: &[Value]) -> Option<Value> {
    let first = a.first().unwrap_or(&Value::Null);
    let second = a.get(1).unwrap_or(&Value::Null);
    let target = || object(first);
    let opened = |value: &Value| {
        let target = object(value)?;
        Some(Opened {
            target,
            ..Opened::default()
        })
    };
    Some(match hook {
        "agentSection" => kind.agent_section(&target()?).into(),
        "checkExtra" => {
            let rule = second["rule"].as_str()?.to_owned();
            let mut decided: Decided = allowlist::Decision::Allowed { rule, trace: None }.into();
            decided.argv = words(&second["argv"]);
            decided.command = second["command"].as_str().map(str::to_owned);
            decided.prefix = second["prefix"].as_str().map(str::to_owned);
            kind.check_extra(&target()?, &decided).into()
        }
        "freeSample" => {
            let ports = first["v"].as_array()?.iter();
            let taken = ports
                .map(|p| u16::try_from(p.as_u64()?).ok())
                .collect::<Option<BTreeSet<u16>>>()?;
            kind.free_sample(&taken)?.into_iter().map(Value::Object).collect()
        }
        // What `open` holds as a live thing cannot be made here: those records are left to their parts.
        "record" if !["mcp", "kubernetes"].contains(&kind.names().key) => {
            let own = env(&second["env"]).unwrap_or_default();
            let selected = objects(&second["selected"]).unwrap_or_default();
            let files = words(&second["secretFiles"]).unwrap_or_default();
            let ctx = RecordCtx {
                env: &own,
                selected: &selected,
                secret_files: &files,
                reviewed: second["reviewed"] == true,
            };
            Value::Object(kind.record(&open_target(first)?, &ctx))
        }
        "sessionFiles" => {
            let opened = first.as_array()?.iter().map(open_target).collect::<Option<Vec<_>>>()?;
            let list: Vec<&Opened> = opened.iter().collect();
            let own = env(&second["env"]).unwrap_or_default();
            let files = kind.session_files(&list, &own).into_iter();
            files
                .map(|file| json!({ "name": file.name, "text": file.text }))
                .collect()
        }
        "wordPlaces" => {
            let places = kind.word_places(first)?;
            let words = places.words.iter();
            let words: Vec<Value> = words
                .map(|w| json!({ "at": w.at, "length": w.length, "kept": w.kept }))
                .collect();
            json!({ "text": places.text, "words": words, "rawKept": places.raw_kept })
        }
        "checkInput" => kind.check_input(&words(first)?),
        // The count of mcp is of what its `open` holds.
        "count" if kind.names().key != "mcp" => {
            json!(kind.count(&target()?, &opened(&second["target"]).unwrap_or_default(), None))
        }
        "downMessage" => {
            let state = second.as_str().unwrap_or("down");
            kind.down_message(&target().unwrap_or_default(), state, &Opened::default())
                .into()
        }
        "hiddenForms" => kind.hidden_forms(&target()?, &env(second)?).into(),
        "hiddenNow" => kind.hidden_now(&opened(&first["target"])?).into(),
        "listFields" => Value::Object(kind.list_fields(&target()?)),
        "notForReview" => json!(kind.not_for_review(&words(first)?)),
        "wordsNotForReview" => json!(kind.words_not_for_review(&words(first)?)),
        "openingMessage" => kind
            .opening_message(&target()?, second["extraCaBundle"].as_str())
            .into(),
        "passwordWay" => json!(kind.password_way(&target()?)),
        "ports" => json!(kind.ports(&objects(first)?)),
        "reviewServerCheck" => kind.review_server_check(&target()?, &object(second)?).into(),
        "ruleWarnings" => json!(kind.rule_warnings(&target()?)),
        "scrubDirs" => {
            let dirs = kind.scrub_dirs(&objects(first)?).into_iter();
            dirs.map(|(dir, label)| json!({ "dir": dir, "label": label })).collect()
        }
        "scrubText" => kind.scrub_text(first.as_str()?.to_owned(), &objects(second)?).into(),
        "secretFiles" => kind.secret_files(&objects(first)?).into(),
        "secrets" => {
            let secrets = kind.secrets(&target()?);
            let mut out = json!({ "env": secrets.env, "files": secrets.files });
            if !secrets.users.is_empty() {
                out["users"] = secrets.users.into();
            }
            if !secrets.optional_at_reconnect.is_empty() {
                out["optionalAtReconnect"] = secrets.optional_at_reconnect.into();
            }
            out
        }
        "shownSecrets" => kind.shown_secrets(&target()?).into(),
        "sshMayAsk" => kind.ssh_may_ask(&target()?).into(),
        "tool.auditedDetail" => json!(kind.audited_detail(first)),
        "tool.detailText" => json!(kind.detail_text(&target()?)),
        "tunnelProblem" => json!(kind.tunnel_problem(&target()?)),
        "tunnelTo" => match kind.tunnel_to(&target()?, &env(second).unwrap_or_default()) {
            Ok(address) => address.into(),
            Err(error) => json!({ "error": error }),
        },
        // mssql records the system that it decides for.
        "valueProblem" => match a.get(3).and_then(Value::as_str) {
            Some(platform) if kind.names().key == "mssql" => {
                let tunnelled = a.get(2).and_then(|options| options.get("tunnel")) == Some(&json!(true));
                json!(ksp_sql::mssql::Mssql.value_problem_on(&target()?, &env(second)?, tunnelled, platform))
            }
            _ => json!(kind.value_problem(&target()?, &env(second)?, a.get(2) == Some(&json!(true)))),
        },
        _ => return None,
    })
}

fn written(hook: &str, value: &Value) -> String {
    let mut value = value.clone();
    if let Some(list) = value.as_array_mut().filter(|_| ANY_ORDER.contains(&hook)) {
        list.sort_by_key(js::stringify);
    }
    js::stringify(&value)
}

/// Where the values that differ are, each with what stands there; the rest is left out.
fn differences(at: &str, node: &Value, rust: &Value, out: &mut Vec<String>) {
    match (node, rust) {
        (Value::Object(n), Value::Object(r)) if n.keys().eq(r.keys()) => {
            for (key, value) in n {
                differences(&format!("{at}.{key}"), value, &r[key], out);
            }
        }
        (Value::Array(n), Value::Array(r)) if n.len() == r.len() => {
            for (i, (value, other)) in n.iter().zip(r).enumerate() {
                differences(&format!("{at}[{i}]"), value, other, out);
            }
        }
        _ if js::stringify(node) != js::stringify(rust) => out.push(format!(
            "  at {at}: node {} | rust {}",
            js::stringify(node),
            js::stringify(rust)
        )),
        _ => {}
    }
}

/// The recordings were made in folders under /tmp, which a Mac has as a link: the hooks that ask for real places add
/// them there, as Node does. Both sides get the same folders by the real name of /tmp, which holds no link.
const RECORDED_UNDER: &str = "/tmp/ks-";

fn lines(key: &str) -> impl Iterator<Item = Value> {
    let tmp = std::fs::canonicalize("/tmp").expect("the real place of /tmp");
    let under = format!("{}/ks-", tmp.to_str().expect("UTF-8"));
    let path = format!(
        "{}/../../answers/kinds.{key}.index.jsonl.gz",
        env!("CARGO_MANIFEST_DIR")
    );
    let file = std::fs::File::open(path).expect("the recorded answers of the kind");
    BufReader::new(flate2::read::MultiGzDecoder::new(file))
        .lines()
        .map(move |line| js::parse_lossy(&line.expect("a line").replace(RECORDED_UNDER, &under)).expect("JSON"))
}

#[test]
fn every_hook_of_every_kind_answers_as_node() {
    let mut wrong = Vec::new();
    let mut without = Vec::new();
    for kind in ksp_kinds::all().iter() {
        let key = kind.names().key;
        // By hook: the recorded calls, and those that could be given to the kind.
        let mut counts: BTreeMap<String, (u32, u32, u32)> = BTreeMap::new();
        for line in lines(key) {
            let Some(hook) = line["f"].as_str().and_then(|f| f.strip_prefix("default.")) else {
                continue;
            };
            if !HOOKS.contains(&hook) || line["marked"] == true {
                continue;
            }
            let count = counts.entry(hook.to_owned()).or_default();
            count.0 += 1;
            // Where Node throws, the trait has no error to give. A number that JSON does not hold stands as a marker.
            let Some(node) = line.get("r") else { continue };
            if js::stringify(&line).contains(r#"{"$":"number""#) {
                continue;
            }
            let (node, args) = (defined(node), defined(&line["a"]));
            // `ports` of Node gives an entry that is not yet validated back as it is; the Rust list holds numbers.
            if hook == "ports" && node.as_array().is_some_and(|list| !list.iter().all(Value::is_number)) {
                continue;
            }
            let Some(got) = answer(kind, hook, args.as_array().expect("the arguments")) else {
                continue;
            };
            count.1 += 1;
            let got = answers::in_node_words(got);
            if written(hook, &got) != written(hook, &node) {
                count.2 += 1;
                if count.2 <= 2 {
                    let mut at = Vec::new();
                    differences("", &node, &got, &mut at);
                    wrong.push(format!("{key} {hook}\n{}", at.join("\n")));
                }
            }
        }
        for (hook, (recorded, asked, differ)) in &counts {
            println!("{key} {hook}: {recorded} recorded, {asked} compared, {differ} differ");
        }
        without.extend(
            counts
                .iter()
                .filter(|(_, c)| c.1 == 0)
                .map(|(hook, _)| format!("{key} {hook}")),
        );
    }
    let shown: BTreeSet<&String> = wrong.iter().collect();
    assert!(
        wrong.is_empty(),
        "{} differ:\n{}",
        wrong.len(),
        shown.iter().map(|w| w.as_str()).collect::<Vec<_>>().join("\n")
    );
    // Of what `open` holds live: the record of kubernetes is held by ksp-kube `answers`, the record and the count of
    // mcp by ksp-mcpkind `kind`.
    assert_eq!(
        without,
        ["kubernetes record", "mcp count", "mcp record"],
        "recorded, and none of it compared"
    );
}
