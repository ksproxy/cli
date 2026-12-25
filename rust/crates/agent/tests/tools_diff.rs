//! Random calls of the tools against Node (tests/diff/make.mjs): the answer and the audit log, byte for byte.
//! KSP_DIFF names another file of cases, for a longer run.

use ksp_agent::expose::{exposed_of, parse_expose};
use ksp_agent::tools::{BrokerContext, CallContext, OpenState, OpenTarget, View, answer_call, call_tool};
use ksp_base::traits::{Boxed, Certainty, Kinds, Opened, Reviewed};
use ksp_base::{Env, Object, js, stand_ins::StandInLink};
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::sync::Arc;
use tokio::sync::watch;

mod common;
use common::{diff_kinds, only_one_in};

const NO_KEY: fn(&ksp_base::Env) -> Option<String> = |_| None;

// The folder of make.mjs: the length of a path decides where an output is cut.
const W: &str = "/var/tmp/ksdiff";

fn env() -> Env {
    let path = std::env::var("PATH").expect("PATH");
    [
        ("PATH", path),
        ("HOME", format!("{W}/home")),
        ("KSPROXY_STATE_DIR", format!("{W}/st")),
        ("KSPROXY_CONFIG_DIR", format!("{W}/cfg")),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect()
}

fn bytes(chunks: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    for chunk in chunks.as_array().expect("chunks") {
        let one: Vec<u8> = match &chunk[0] {
            Value::String(text) => text.clone().into_bytes(),
            unit => unit["b"]
                .as_array()
                .expect("bytes")
                .iter()
                .map(|b| b.as_u64().unwrap_or(0) as u8)
                .collect(),
        };
        for _ in 0..chunk[1].as_u64().expect("a count") {
            out.extend_from_slice(&one);
        }
    }
    out
}

fn audit() -> Vec<String> {
    let file = format!("{W}/st/logs/audit.log");
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    std::fs::remove_file(&file).ok();
    text.lines()
        .map(|line| {
            let Ok(Value::Object(mut entry)) = js::parse_lossy(line) else {
                return line.to_owned();
            };
            entry.shift_remove("ts");
            if entry.contains_key("callId") {
                entry.insert("callId".into(), "ID".into());
            }
            if entry.contains_key("durationMs") {
                entry.insert("durationMs".into(), 0.into());
            }
            js::stringify(&entry.into())
        })
        .collect()
}

// What Node wrote, with half a surrogate pair as U+FFFD (DIFFERENCES.md).
fn expected(one: &Value) -> (String, bool, Vec<String>) {
    let audit = one["audit"].as_array().expect("audit").iter().map(|line| {
        let Ok(Value::Object(entry)) = js::parse_lossy(line.as_str().expect("a line")) else {
            panic!("an audit line");
        };
        js::stringify(&entry.into())
    });
    let answer = &one["answer"];
    (
        answer["text"].as_str().expect("text").to_owned(),
        answer["isError"] == true,
        audit.collect(),
    )
}

// What the reviewer of make.mjs says; one that throws is no review.
fn reviewed(one: &Value) -> Reviewed {
    let given = &one["review"];
    let text = |key: &str| given[key].as_str().unwrap_or_default().to_owned();
    match given["allowed"].as_bool() {
        Some(true) => Reviewed::Approved {
            certainty: if given["certainty"] == "sure" {
                Certainty::Sure
            } else {
                Certainty::Likely
            },
            reason: text("reason"),
        },
        Some(false) => Reviewed::Not { short: text("short") },
        None => Reviewed::Not {
            short: "review not available".to_owned(),
        },
    }
}

fn object(value: &Value) -> Object {
    value.as_object().cloned().unwrap_or_default()
}

async fn broker(kinds: &Kinds, env: &Env, platform: &str, one: &Value) -> (String, bool) {
    let target = object(&js::parse_lossy(one["target"].as_str().expect("a target")).expect("JSON"));
    let mut extras = object(&one["extras"]);
    let mut result = object(&one["flags"]);
    for (key, chunks) in [("stdout", &one["out"]), ("stderr", &one["err"])] {
        result.insert(key.into(), String::from_utf8_lossy(&bytes(chunks)).into_owned().into());
    }
    extras.insert("result".into(), result.into());
    let secrets: Env = object(&one["secrets"])
        .into_iter()
        .map(|(k, v)| (k, v.as_str().unwrap_or_default().to_owned()))
        .collect();
    let name = target.get("name").map_or_else(|| "undefined".to_owned(), js::to_text);
    let state = match one["open"].as_str() {
        Some("none") => None,
        Some("connecting") => Some(OpenState::Connecting),
        _ => Some(OpenState::Open(Arc::new(OpenTarget {
            target: target.clone(),
            secrets,
            opened: Arc::new(Opened {
                target: object(&one["inventory"]),
                extras,
                ..Opened::default()
            }),
            running: None,
            cut: None,
        }))),
    };
    let key = format!("fakeb:{name}");
    let session = one["session"].as_str().expect("a session").replace("\"@PID\"", "1");
    let session = js::parse_lossy(&session).expect("JSON");
    let given = reviewed(one);
    let review = move |_subject: Value| -> Boxed<'static, Reviewed> {
        let given = given.clone();
        Box::pin(async move { given })
    };
    let (_send, signal) = watch::channel(false);
    let ctx = BrokerContext {
        kinds,
        session: &session,
        env,
        signal,
        review: &review,
        stderr: &|_| {},
        platform,
        key_file: &NO_KEY,
    };
    let request = one["request"].clone();
    let answer = answer_call(&request, |asked| state.clone().filter(|_| asked == key), &ctx).await;
    (answer.text, answer.is_error)
}

async fn call(kinds: &Kinds, env: &Env, platform: &str, one: &Value) -> (String, bool) {
    let session = one["session"].as_str().expect("a session");
    let session = session.replace("\"@PID\"", &std::process::id().to_string());
    std::fs::write(format!("{W}/st/session/session.json"), session).expect("written");
    std::fs::write(format!("{W}/st/session/out"), bytes(&one["out"])).expect("written");
    std::fs::write(format!("{W}/st/session/err"), bytes(&one["err"])).expect("written");
    let link = StandInLink {
        answer: ksp_base::broker::CallAnswer {
            answer: ksp_base::broker::call_refusal("not used", None),
            not_sent: None,
        },
        review: reviewed(one),
    };
    let mut ctx = CallContext::new(kinds, &link, env, &|_| {}, &NO_KEY);
    if let Some(prefix) = one["project"].as_str() {
        ctx.view = View {
            prefix: Some(prefix.to_owned()),
            gone: Some("gone".to_owned()),
        };
    }
    ctx.origin = one["origin"].as_object().cloned();
    // What a caller of `ksproxy expose` sees.
    if let Some(words) = one["only"].as_array() {
        let words: Vec<&str> = words.iter().filter_map(Value::as_str).collect();
        let entries = parse_expose(kinds, &words).expect("entries");
        ctx.only = exposed_of(Some(&entries), None);
    }
    ctx.platform = platform;
    let args = js::parse_lossy(one["args"].as_str().expect("args")).expect("JSON");
    let answer = call_tool(one["name"].as_str().expect("a name"), &args, &ctx).await;
    (answer.text, answer.is_error)
}

#[tokio::test(flavor = "multi_thread")]
async fn random_calls_answer_as_node() {
    // One test, as both use the folder of make.mjs. Each recording is that of Node under the platform it names, so
    // both run on each machine.
    let _folder = only_one_in(W);
    match std::env::var("KSP_DIFF") {
        Ok(file) => {
            compare(
                &file,
                &std::env::var("KSP_PLATFORM").unwrap_or_else(|_| "linux".to_owned()),
            )
            .await
        }
        Err(_) => {
            compare(
                concat!(env!("CARGO_MANIFEST_DIR"), "/tests/diff/cases.jsonl.gz"),
                "linux",
            )
            .await;
            compare(
                concat!(env!("CARGO_MANIFEST_DIR"), "/tests/diff/darwin.jsonl.gz"),
                "darwin",
            )
            .await;
        }
    }
}

async fn compare(file: &str, platform: &str) {
    std::fs::remove_dir_all(W).ok();
    for dir in ["st/session", "st/logs", "home", "cfg", "dir-one/sub"] {
        std::fs::create_dir_all(format!("{W}/{dir}")).expect("the folder");
    }
    let (kinds, env) = (diff_kinds(), env());
    let reader = BufReader::new(flate2::read::MultiGzDecoder::new(
        std::fs::File::open(file).expect("the cases"),
    ));
    let (mut count, mut wrong) = (0, Vec::new());
    for line in reader.lines() {
        let one = js::parse_lossy(&line.expect("a line")).expect("JSON");
        count += 1;
        let got = if one["via"] == "broker" {
            broker(&kinds, &env, platform, &one).await
        } else {
            call(&kinds, &env, platform, &one).await
        };
        let got = (got.0, got.1, audit());
        let want = expected(&one);
        if got != want && wrong.len() < 4 {
            let short = |text: &str| text.chars().take(600).collect::<String>();
            wrong.push(format!(
                "case {count}: {} {} {}\n  Node: {} {}\n  Rust: {} {}\n  Node log: {:?}\n  Rust log: {:?}",
                one["via"],
                one["args"],
                one["request"],
                want.1,
                short(&want.0),
                got.1,
                short(&got.0),
                want.2,
                got.2
            ));
        } else if got != want {
            wrong.push(String::new());
        }
    }
    std::fs::remove_dir_all(W).ok();
    println!("{count} cases");
    assert!(
        wrong.is_empty(),
        "{} of {count} differ; the first:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    assert!(count > 1000);
}
