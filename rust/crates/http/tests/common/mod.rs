//! What the tests of the three kinds share: the calls of a kind object as the recorded answers hold them.

#![allow(dead_code)]

use ksp_base::allowlist::marked;
use ksp_base::answers;
use ksp_base::http::request::Request;
use ksp_base::traits::{Boxed, Duplex, Kind, Opened, RecordCtx, Tunnel, ValidateCtx};
use ksp_base::{Env, Object, js};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::io::{BufRead, BufReader};
use std::sync::atomic::{AtomicUsize, Ordering};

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

/// The functions that show an address, or are about one.
pub fn check_address(kind: &dyn Kind, module: &str) {
    let env = Env::default();
    answers::check(module, "default.record", |a| {
        let reviewed = a[1]["reviewed"] == true;
        Ok(kind
            .record(&opened(object(&a[0]["target"])), &record_ctx(&env, reviewed))
            .into())
    });
    answers::check(module, "default.openingMessage", |a| {
        Ok(kind.opening_message(&object(&a[0]), None).into())
    });
    for pair in recorded(module, "default.ruleWarnings") {
        let got = kind.rule_warnings(&object(&pair["a"][0])).expect("warnings");
        let got = answers::in_node_words(got.into());
        assert_eq!(js::stringify(&got), js::stringify(&pair["r"]), "{}", pair["a"]);
    }
    answers::check(module, "default.hiddenNow", |a| {
        Ok(kind.hidden_now(&opened(object(&a[0]["target"]))).into())
    });
    answers::check(module, "default.tunnelTo", |a| {
        Ok(kind.tunnel_to(&object(&a[0]), &Env::default()).map(Value::from)?)
    });
    answers::check(module, "default.tunnelChecksCertificate", |a| {
        Ok(kind.tunnel_checks_certificate(&object(&a[0])).into())
    });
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

/// `validate` against the recorded answers.
pub fn check_validate(kind: &dyn Kind, module: &str) {
    for pair in recorded(module, "default.validate") {
        let a = &pair["a"];
        let entry = object(&without_undefined(&a[0]));
        let reviewers = object(&a[2]["reviewers"]);
        let mut seen = BTreeSet::new();
        let mut ctx = ValidateCtx {
            reviewers: &reviewers,
            seen_ports: &mut seen,
        };
        match kind.validate(&entry, a[1].as_str().expect("a place"), &mut ctx) {
            Ok(target) => assert_eq!(js::stringify(&target.into()), js::stringify(&pair["r"]), "{a}"),
            Err(error) => assert_eq!(Some(error.0.as_str()), pair["e"]["message"].as_str(), "{a}"),
        }
    }
}

pub fn record_ctx<'a>(env: &'a Env, reviewed: bool) -> RecordCtx<'a> {
    RecordCtx {
        env,
        selected: &[],
        secret_files: &[],
        reviewed,
    }
}

/// A tunnel whose streams are plain connections to a port of this machine.
pub struct Tunneled {
    port: Option<u16>,
    made: AtomicUsize,
}

impl Tunneled {
    pub fn to(port: u16) -> Tunneled {
        Tunneled {
            port: Some(port),
            made: AtomicUsize::new(0),
        }
    }

    /// One that gives no stream.
    pub fn failing() -> Tunneled {
        Tunneled {
            port: None,
            made: AtomicUsize::new(0),
        }
    }

    pub fn made(&self) -> usize {
        self.made.load(Ordering::SeqCst)
    }
}

impl Tunnel for Tunneled {
    fn connect(&self) -> Boxed<'_, Result<Box<dyn Duplex>, String>> {
        self.made.fetch_add(1, Ordering::SeqCst);
        Box::pin(async {
            let port = self.port.ok_or("no stream")?;
            let stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await;
            stream
                .map(|s| Box::new(s) as Box<dyn Duplex>)
                .map_err(|e| e.to_string())
        })
    }
}
