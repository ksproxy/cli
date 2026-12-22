//! Whole request lines at random against Node's `serve` (tests/lines/make.mjs): every line of the output and every
//! entry of the log. KSP_LINES names another file of streams, for a longer run.

use ksp_agent::mcp::{LIST_POLL, ListWatch, OneList, OneProject, serve};
use ksp_agent::session_tools::SessionStamp;
use ksp_base::broker::{CallAnswer, NotSent, call_refusal};
use ksp_base::checks::InventoryError;
use ksp_base::traits::{Boxed, CallOptions, Kinds, Reviewed, SessionLink, Stop};
use ksp_base::{Env, Object, js, rules_id};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, ReadBuf};

mod common;
use common::{diff_kinds, recorded_kinds};

// The folder of make.mjs.
const W: &str = "/var/tmp/ksmcp";

// The kinds with the definitions of the JavaScript kinds, and the two test kinds.
fn kinds() -> Kinds {
    let mut kinds = recorded_kinds();
    kinds
        .0
        .extend(diff_kinds().0.into_iter().filter(|k| k.names().key.starts_with("fake")));
    kinds
}

/// No session listens on the socket, and no reviewer.
struct NoSession;

impl SessionLink for NoSession {
    fn call<'a>(
        &'a self,
        _socket: &'a str,
        request: &'a Value,
        _wait: Duration,
        options: CallOptions<'a>,
    ) -> Boxed<'a, CallAnswer> {
        let name = request["name"].as_str().unwrap_or_default();
        let why = "the session did not answer";
        let answer = call_refusal(why, options.word.map(|word| (word, name)));
        Box::pin(async move {
            CallAnswer {
                answer,
                not_sent: Some(NotSent {
                    reason: why.to_owned(),
                    short: "session did not answer".to_owned(),
                }),
            }
        })
    }

    fn review<'a>(
        &'a self,
        _socket: &'a str,
        _subject: &'a Value,
        _wait: Duration,
        _leave: Option<Stop>,
    ) -> Boxed<'a, Reviewed> {
        Box::pin(async {
            Reviewed::Not {
                short: "review not available".to_owned(),
            }
        })
    }
}

// Gives the bytes in pieces of changing size, as a pipe can.
struct Pieces {
    bytes: Vec<u8>,
    at: usize,
    seed: u32,
}

impl AsyncRead for Pieces {
    fn poll_read(mut self: Pin<&mut Self>, _cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        self.seed = self.seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        let size = match self.seed >> 29 {
            0 => 1,
            1 => 2,
            2 => 7,
            _ => 4096,
        };
        let left = &self.bytes[self.at..];
        let size = size.min(left.len()).min(buf.remaining());
        buf.put_slice(&left[..size]);
        self.at += size;
        Poll::Ready(Ok(()))
    }
}

// The inventory of make.mjs: an object with nothing or with mcp targets is one, any other text is not.
fn load(file: &str) -> Result<Object, InventoryError> {
    let text = std::fs::read_to_string(file).map_err(|e| InventoryError(e.to_string()))?;
    match js::parse(&text) {
        Ok(Value::Object(inventory)) => Ok(inventory),
        _ => Err(InventoryError("not an inventory".to_owned())),
    }
}

// What Node wrote, with half a surrogate pair as U+FFFD.
fn normal(line: &str) -> String {
    if line.contains("\\ud") {
        js::parse_lossy(line).map_or_else(|_| line.to_owned(), |v| js::stringify(&v))
    } else {
        line.to_owned()
    }
}

fn audit(file: &str) -> Vec<String> {
    let text = std::fs::read_to_string(file).unwrap_or_default();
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

// One stream: what Rust writes and logs, and what Node did.
async fn stream(kinds: &Kinds, one: &Value) -> ((String, Vec<String>), (String, Vec<String>)) {
    std::fs::remove_dir_all(W).ok();
    let project = one["project"].as_str();
    let state = if project == Some("shop") {
        format!("{W}/st/p/shop")
    } else {
        format!("{W}/st")
    };
    for dir in [
        format!("{state}/session"),
        format!("{state}/logs"),
        format!("{W}/cfg/projects"),
        format!("{W}/home"),
    ] {
        std::fs::create_dir_all(dir).expect("the folder");
    }
    let mut env: Env = [
        ("PATH", std::env::var("PATH").expect("PATH")),
        ("HOME", format!("{W}/home")),
        ("KSPROXY_STATE_DIR", format!("{W}/st")),
        ("KSPROXY_CONFIG_DIR", format!("{W}/cfg")),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    if let Some(project) = project {
        env.insert("KSPROXY_PROJECT".into(), project.into());
    }
    let pid = std::process::id().to_string();
    let write = |name: &str, text: &str| std::fs::write(name, text).expect("written");
    if let Some(session) = one["session"].as_str() {
        write(
            &format!("{state}/session/session.json"),
            &session.replace("\"@PID\"", &pid),
        );
    }
    if let Some(inventory) = one["inventory"].as_str() {
        let file = if project == Some("shop") {
            "projects/shop.json"
        } else {
            "inventory.json"
        };
        write(&format!("{W}/cfg/{file}"), inventory);
    }
    if one["tools"].is_array() {
        let file = json!({"version": 1, "pid": std::process::id(), "processStartedAt": null, "tools": one["tools"]});
        write(&format!("{state}/session/mcp-tools.json"), &js::stringify(&file));
    }
    write(&format!("{state}/session/out"), "out é\n");
    write(&format!("{state}/session/err"), "");

    let bytes = js::base64_decode(one["input"].as_str().expect("the input"));
    let seed = u32::try_from(bytes.len()).unwrap_or(0);
    let input = Pieces { bytes, at: 0, seed };
    let mut output = Vec::new();
    let backend = OneProject {
        kinds,
        link: &NoSession,
        env: &env,
        load_inventory: &load,
        stderr: &|_| {},
    };
    let watch = ListWatch::new(OneList {
        kinds,
        env: &env,
        load_inventory: &load,
        session: SessionStamp::default(),
    });
    let (_send, mut signals) = tokio::sync::mpsc::unbounded_channel();
    let code = serve(input, &mut output, &backend, watch, LIST_POLL, &mut signals).await;
    assert_eq!(code, 0);
    let written = String::from_utf8(output).expect("text");
    let expected = one["output"].as_str().expect("the output");
    let want = expected
        .split_inclusive('\n')
        .map(|l| normal(l.trim_end_matches('\n')))
        .collect::<Vec<_>>();
    let got = written
        .split_inclusive('\n')
        .map(|l| l.trim_end_matches('\n').to_owned())
        .collect::<Vec<_>>();
    let log = audit(&format!("{state}/logs/audit.log"));
    let node_log = one["audit"].as_array().expect("audit").iter().map(|l| {
        let line = l.as_str().expect("a line");
        let Ok(Value::Object(mut entry)) = js::parse_lossy(line) else {
            return line.to_owned();
        };
        // Until SHA-256 has its package.
        if rules_id::rules_id("ssh", None, None).is_none() {
            entry.shift_remove("rulesVersion");
        }
        js::stringify(&entry.into())
    });
    ((got.join("\n"), log), (want.join("\n"), node_log.collect()))
}

// The first place where the two differ.
fn difference(got: &[&str], want: &[&str]) -> String {
    let at = got
        .iter()
        .zip(want)
        .position(|(a, b)| a != b)
        .unwrap_or(got.len().min(want.len()));
    let short = |line: Option<&&str>| line.map(|l| l.chars().take(500).collect::<String>());
    format!(
        "line {at} of {} and {}\n  Node: {:?}\n  Rust: {:?}",
        want.len(),
        got.len(),
        short(want.get(at)),
        short(got.get(at))
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn random_request_lines_are_answered_as_node() {
    let file = std::env::var("KSP_LINES")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/tests/lines/cases.jsonl.gz").to_owned());
    let reader = BufReader::new(flate2::read::MultiGzDecoder::new(
        std::fs::File::open(&file).expect("the streams"),
    ));
    let kinds = kinds();
    let (mut streams, mut answers, mut wrong) = (0, 0, Vec::new());
    for line in reader.lines() {
        let one = js::parse_lossy(&line.expect("a line")).expect("JSON");
        streams += 1;
        let ((got, got_log), (want, want_log)) = stream(&kinds, &one).await;
        answers += want.lines().count();
        if got != want {
            let (got, want): (Vec<&str>, Vec<&str>) = (got.split('\n').collect(), want.split('\n').collect());
            wrong.push(format!("stream {streams}: {}", difference(&got, &want)));
        } else if got_log != want_log {
            let got: Vec<&str> = got_log.iter().map(String::as_str).collect();
            let want: Vec<&str> = want_log.iter().map(String::as_str).collect();
            wrong.push(format!("stream {streams}, log: {}", difference(&got, &want)));
        }
    }
    std::fs::remove_dir_all(W).ok();
    println!("{streams} streams, {answers} answers");
    let shown = wrong.iter().take(5).cloned().collect::<Vec<_>>().join("\n");
    assert!(
        wrong.is_empty(),
        "{} of {streams} streams differ; the first:\n{shown}",
        wrong.len()
    );
    assert!(answers > 2000);
}
