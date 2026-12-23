//! What the tests of the three kinds share: the calls of a kind object as the recorded answers hold them.

#![allow(dead_code)]

use ksp_base::allowlist::marked;
use ksp_base::answers;
use ksp_base::checks::Checked;
use ksp_base::http::request::Request;
use ksp_base::traits::{Kind, Opened, RecordCtx, ValidateCtx};
use ksp_base::{Env, Object, js};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::io::{BufRead, BufReader};

pub const ADDRESS_WAITS: &str = "a URL cannot be read yet";

pub fn object(value: &Value) -> Object {
    value.as_object().cloned().unwrap_or_default()
}

pub fn env(value: &Value) -> Env {
    object(value)
        .iter()
        .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
        .collect()
}

/// A recorded request of the reader, as `read_request` gives it.
pub fn request(value: &Value) -> Request {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    Request {
        method: text(&value["method"]),
        segments: texts(&value["segments"]),
        query: value["query"]
            .as_array()
            .map(|pairs| pairs.iter().map(|p| (text(&p[0]), text(&p[1]))).collect())
            .unwrap_or_default(),
        body: value.get("body").and_then(Value::as_str).map(str::to_owned),
    }
}

pub fn texts(value: &Value) -> Vec<String> {
    let list = value.as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()
}

/// An `Opened` with nothing but the inventory target.
pub fn opened(target: Object) -> Opened {
    Opened {
        target,
        extras: Object::new(),
        held: None,
        warn: None,
        notes: Vec::new(),
        unused_secrets: Vec::new(),
        tunnel: None,
    }
}

/// A marked call of `decide` has the trace before `argv` in Node; `to_json` puts it last.
pub fn trace_first(value: Value) -> Value {
    let mut out = object(&value);
    if out.get("allowed") == Some(&Value::Bool(true))
        && let Some(trace) = out.shift_remove("trace")
    {
        let mut ordered = Object::new();
        for (key, item) in out {
            if key == "argv" {
                ordered.insert("trace".into(), trace.clone());
            }
            ordered.insert(key, item);
        }
        ordered.entry("trace").or_insert(trace);
        return ordered.into();
    }
    out.into()
}

/// `decide` against the recorded answers. A match that Node gives up on after 100 ms can end here, where it has 400 ms
/// (rust/DIFFERENCES.md): such a call is counted, and at most a few are.
fn check_decide(kind: &dyn Kind, module: &str) {
    let mut node_gave_up = 0;
    for pair in recorded(module, "default.decide") {
        let target = object(&pair["a"][0]);
        let run = || kind.decide(&target, &pair["a"][1], &Env::default()).to_json();
        let got = if pair["marked"] == true {
            trace_first(marked(run))
        } else {
            run()
        };
        let (got, want) = (js::stringify(&answers::in_node_words(got)), js::stringify(&pair["r"]));
        if got != want && want.contains("took longer than 100 ms") {
            node_gave_up += 1;
        } else {
            assert_eq!(got, want, "{}", pair["a"]);
        }
    }
    assert!(node_gave_up <= 8, "{node_gave_up} calls that Node gave up on");
    println!("decide: {node_gave_up} calls that Node gave up on");
}

/// The functions that show an address, in all but the address: that waits for `ksp-base`. `field` is the name of the
/// address in the inventory.
pub fn check_around_address(kind: &dyn Kind, module: &str, field: &str) {
    let env = Env::default();
    for pair in recorded(module, "default.record") {
        let a = &pair["a"];
        let reviewed = a[1]["reviewed"] == true;
        let mut record = kind.record(&opened(object(&a[0]["target"])), &record_ctx(&env, reviewed));
        // Only the address may differ until it can be shown.
        if record.contains_key("baseUrl") {
            record.insert("baseUrl".into(), pair["r"]["baseUrl"].clone());
        }
        assert_eq!(js::stringify(&record.into()), js::stringify(&pair["r"]), "{a}");
    }
    for pair in recorded(module, "default.openingMessage") {
        let got = kind.opening_message(&object(&pair["a"][0]), None);
        let after = |text: &str| text.split_once(", ").map(|(_, auth)| auth.to_owned());
        assert_eq!(
            after(&got),
            after(pair["r"].as_str().unwrap_or_default()),
            "{}",
            pair["a"]
        );
    }
    for pair in recorded(module, "default.ruleWarnings") {
        let got = kind.rule_warnings(&object(&pair["a"][0])).expect("warnings");
        let of_address = |w: &String| w.starts_with(&format!("{field}:")) || w.starts_with(&format!("{field}."));
        let want: Vec<String> = texts(&pair["r"]).into_iter().filter(|w| !of_address(w)).collect();
        let got = answers::in_node_words(got.into());
        assert_eq!(texts(&got), want, "{}", pair["a"]);
    }
    answers::check(module, "default.tunnelTo", |a| {
        Ok(kind.tunnel_to(&object(&a[0]), &Env::default()).map(Value::from)?)
    });
    for pair in recorded(module, "default.tunnelChecksCertificate") {
        let got = kind.tunnel_checks_certificate(&object(&pair["a"][0]));
        assert_eq!(Value::Bool(got), pair["r"], "{}", pair["a"]);
    }
}

/// Every function of the kind object that needs no address, against the recorded answers.
pub fn check_texts(kind: &dyn Kind, module: &str) {
    check_decide(kind, module);
    answers::check(module, "default.tool.auditedDetail", |a| {
        Ok(kind.audited_detail(&a[0]).ok_or("no detail")?)
    });
    answers::check(module, "default.tool.detailText", |a| {
        Ok(kind.detail_text(&object(&a[0])).ok_or("no text")?.into())
    });
    answers::check(module, "default.checkInput", |a| {
        let mut input = kind.check_input(&texts(&a[0]));
        // Node has the key with no value, which every reader takes as no key.
        for key in ["method", "path"] {
            if input.get(key).is_none() {
                input[key] = answers::undefined();
            }
        }
        Ok(input)
    });
    answers::check(module, "default.secrets", |a| {
        let secrets = kind.secrets(&object(&a[0]));
        let mut out = json!({ "env": secrets.env, "files": secrets.files });
        if !secrets.users.is_empty() {
            out["users"] = secrets.users.into();
        }
        Ok(out)
    });
    answers::check(module, "default.agentSection", |a| {
        Ok(kind.agent_section(&object(&a[0])).into())
    });
    answers::check(module, "default.open", |a| {
        let problem = kind.value_problem(&object(&a[0]), &env(&a[1]["secrets"]), false);
        Ok(match problem {
            None => json!({ "ok": true, "extras": {} }),
            Some(error) => json!({ "ok": false, "error": error }),
        })
    });
    // The values are hidden in any order; Node's is that of the object, `Env` keeps them by name.
    for pair in recorded(module, "default.hiddenForms") {
        let mut got = kind.hidden_forms(&object(&pair["a"][0]), &env(&pair["a"][1]));
        let mut want = texts(&pair["r"]);
        got.sort();
        want.sort();
        assert_eq!(got, want, "{}", pair["a"]);
    }
}

/// The recorded calls of one function, for a comparison that `answers::check` cannot make: a call that waits for a
/// function of `ksp-base` is counted, not compared.
pub fn recorded(module: &str, function: &str) -> Vec<Value> {
    let path = format!("{}/../../answers/{module}.jsonl.gz", env!("CARGO_MANIFEST_DIR"));
    let file = std::fs::File::open(path).expect("the answers");
    let lines = BufReader::new(flate2::read::MultiGzDecoder::new(file)).lines();
    lines
        .map(|line| js::parse(&line.expect("a line")).expect("JSON"))
        .filter(|pair| pair["f"] == function)
        .collect()
}

/// A recorded value without the keys whose value was `undefined`: an inventory has none.
fn without_undefined(value: &Value) -> Value {
    match value {
        Value::Object(object) => object
            .iter()
            .filter(|(_, v)| !answers::is_undefined(v))
            .map(|(k, v)| (k.clone(), without_undefined(v)))
            .collect::<Object>()
            .into(),
        Value::Array(items) => items.iter().map(without_undefined).collect::<Vec<_>>().into(),
        other => other.clone(),
    }
}

/// The rest of `validate` of a kind, after the address: the entry, the address, the place and the reviewers.
pub type Rest<'a> = dyn Fn(&Object, String, &str, &mut ValidateCtx<'_>) -> Checked<Object> + 'a;

/// `validate` against the recorded answers. The address of a target waits for the URL reader of `ksp-base`; until then
/// `rest` is called with the address that Node made of it, and the calls that Node refuses for the address wait. Returns
/// how many were compared and how many wait.
pub fn check_validate(kind: &dyn Kind, module: &str, rest: &Rest<'_>) -> (usize, usize) {
    let (mut compared, mut waits) = (0, 0);
    for pair in recorded(module, "default.validate") {
        let a = &pair["a"];
        let entry = object(&without_undefined(&a[0]));
        let place = a[1].as_str().expect("a place");
        let reviewers = object(&a[2]["reviewers"]);
        let mut seen = BTreeSet::new();
        let mut ctx = ValidateCtx {
            reviewers: &reviewers,
            seen_ports: &mut seen,
        };
        let message = pair["e"]["message"].as_str();
        let got = match kind.validate(&entry, place, &mut ctx) {
            Err(error) if error.0.contains(ADDRESS_WAITS) => {
                let of_address = message.is_some_and(|m| {
                    m.strip_prefix(place)
                        .is_some_and(|m| m.starts_with(": baseUrl:") || m.starts_with(": url:"))
                });
                if of_address {
                    waits += 1;
                    continue;
                }
                let href = pair["r"]["baseUrl"].as_str().unwrap_or("https://web1.example.com/");
                rest(&entry, href.to_owned(), place, &mut ctx)
            }
            got => got,
        };
        compared += 1;
        match got {
            Ok(target) => assert_eq!(js::stringify(&target.into()), js::stringify(&pair["r"]), "{a}"),
            Err(error) => assert_eq!(Some(error.0.as_str()), message, "{a}"),
        }
    }
    (compared, waits)
}

pub fn record_ctx<'a>(env: &'a Env, reviewed: bool) -> RecordCtx<'a> {
    RecordCtx {
        env,
        selected: &[],
        secret_files: &[],
        reviewed,
    }
}
