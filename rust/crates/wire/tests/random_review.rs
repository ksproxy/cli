//! Random answers of a model, raw requests in pieces and replies, against Node (`tests/random/review.mjs`).

mod common;

use ksp_base::http::{Chunks, Fetch, FetchError, FetchRequest, Reply};
use ksp_base::traits::{Boxed, Certainty, Reviewed};
use ksp_base::{js, paths, stand_ins};
use ksp_wire::review::{
    Judged, ModelAnswer, ReviewOptions, ReviewTarget, ask_review, judge, parse_answer, start_review_server,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::ErrorKind;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};

fn answer_json(answer: &ModelAnswer) -> Value {
    let certainty = answer.certainty.map_or("unsure", Certainty::as_str);
    json!({"verdict": if answer.allow { "allow" } else { "refuse" }, "certainty": certainty, "reason": answer.reason})
}

fn judged(line: &Value) -> Value {
    let given = &line["judge"];
    let result = if given["ok"] == false {
        Err(given["problem"].as_str().unwrap().to_owned())
    } else {
        // The answer as a model writes it; its reason is given as it is, not tidied.
        let answer = parse_answer(Some(&js::stringify(&given["answer"]).into())).unwrap();
        let reason = given["answer"]["reason"].as_str().unwrap().to_owned();
        Ok(ModelAnswer { reason, ..answer })
    };
    match judge(&result, Some(&line["accept"])).unwrap() {
        Judged::Approved { certainty, reason } => {
            json!({"allowed": true, "certainty": certainty.as_str(), "reason": reason})
        }
        Judged::Refused { answer, short } => match answer {
            None => json!({"allowed": false, "short": short}),
            Some(answer) => {
                let answer = answer_json(&answer);
                json!({"allowed": false, "certainty": answer["certainty"], "reason": answer["reason"], "short": short})
            }
        },
    }
}

// A model that answers what the command says.
struct Said;

struct Whole(Option<Vec<u8>>);

impl Chunks for Whole {
    fn next(&mut self) -> Boxed<'_, Result<Option<Vec<u8>>, FetchError>> {
        Box::pin(async { Ok(self.0.take()) })
    }
}

impl Fetch for Said {
    fn fetch<'a>(&'a self, request: FetchRequest<'a>) -> Boxed<'a, Result<Reply, FetchError>> {
        Box::pin(async move {
            let body = js::parse(std::str::from_utf8(request.body.unwrap()).unwrap()).unwrap();
            let asked = js::parse(body["messages"][1]["content"].as_str().unwrap()).unwrap();
            let word = asked["command"][0].as_str().unwrap();
            let (status, body) = if word == "down" {
                return Err(FetchError::default());
            } else if let Some(status) = word.strip_prefix("status ") {
                (status.parse().unwrap(), "no".into())
            } else if let Some(raw) = word.strip_prefix("raw ") {
                (200, raw.into())
            } else {
                let body = json!({"choices": [{"message": {"content": word}}]});
                (200, js::stringify(&body))
            };
            Ok(Reply {
                status,
                headers: Vec::new(),
                body: Box::new(Whole(Some(body.into_bytes()))),
            })
        })
    }
}

// macOS refuses a connection while 128 others wait to be taken.
async fn connect(socket: &str) -> UnixStream {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        match UnixStream::connect(socket).await {
            Err(error) if error.kind() == ErrorKind::ConnectionRefused && Instant::now() < end => {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            connected => return connected.unwrap(),
        }
    }
}

// Whether the answer depends on how much one read gives: a whole line, and with what follows it more than the limit. A
// read gives 8 KiB on macOS and 64 KiB on Linux, where Node made the answers.
fn hangs_on_the_read(line: &Value) -> bool {
    let pieces = line["send"].as_array().unwrap().iter();
    let bytes: Vec<u8> = pieces
        .flat_map(|piece| js::base64_decode(piece.as_str().unwrap()))
        .collect();
    bytes.len() > 16_384
        && bytes
            .iter()
            .position(|byte| *byte == b'\n')
            .is_some_and(|end| end < 16_384)
}

async fn send(socket: String, line: Value) {
    let mut stream = connect(&socket).await;
    let (mut reader, mut writer) = stream.split();
    let write = async {
        for piece in line["send"].as_array().unwrap() {
            // A server that has enough closes.
            writer.write_all(&js::base64_decode(piece.as_str().unwrap())).await.ok();
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
    };
    let mut got = Vec::new();
    let read = async { reader.read_to_end(&mut got).await.ok() };
    tokio::join!(write, read);
    assert_eq!(String::from_utf8(got).unwrap(), line["got"], "{}", js::stringify(&line));
}

#[tokio::test]
async fn random_reviews_answer_as_node() {
    let dir = format!(
        "{}/kw-review-{}",
        std::fs::canonicalize("/tmp").unwrap().display(),
        paths::random_hex(4).unwrap()
    );
    std::fs::create_dir(&dir).unwrap();
    let (mut requests, mut replies, mut targets) = (Vec::new(), Vec::new(), Value::Null);
    for line in common::random_lines("review") {
        if let Some(text) = line.get("parse") {
            let got = parse_answer(Some(text)).map_or(Value::Null, |answer| answer_json(&answer));
            assert_eq!(js::stringify(&got), js::stringify(&line["got"]), "{text}");
        } else if line.get("judge").is_some() {
            assert_eq!(js::stringify(&judged(&line)), js::stringify(&line["got"]), "{line}");
        } else if line.get("send").is_some() {
            if !(cfg!(target_os = "macos") && hangs_on_the_read(&line)) {
                requests.push(line);
            }
        } else if line.get("reply").is_some() {
            replies.push(line);
        } else {
            targets = line["targets"].clone();
        }
    }

    let targets: HashMap<String, ReviewTarget> = targets
        .as_array()
        .unwrap()
        .iter()
        .map(|target| {
            let entry = target[1].as_object().unwrap().clone();
            (
                target[0].as_str().unwrap().to_owned(),
                ReviewTarget { entry, key: None },
            )
        })
        .collect();
    let socket = format!("{dir}/review");
    let options = ReviewOptions {
        kinds: &stand_ins::kinds(),
        socket: &socket,
        targets: Arc::new(Mutex::new(targets)),
        client: Arc::new(Said),
        // Longer than the pieces of a request take on a slow machine.
        request_timeout: Duration::from_secs(4),
    };
    let server = start_review_server(options).unwrap();
    let approvals = requests
        .iter()
        .filter(|line| line["got"].as_str().unwrap().contains("true"))
        .count();
    assert!(
        requests.len() > 2000 && approvals > 200,
        "{} {approvals}",
        requests.len()
    );
    // Those that never end their line wait for the time limit, all at once.
    let mut open = tokio::task::JoinSet::new();
    // Each takes two descriptors here, one at each end; fewer at a time under a low limit of open files.
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: getrlimit writes the two numbers.
    assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &raw mut limit) }, 0);
    let at_once = usize::try_from(limit.rlim_cur.saturating_sub(64) / 4)
        .unwrap_or(usize::MAX)
        .min(200);
    for line in requests {
        while open.len() >= at_once {
            open.join_next().await.unwrap().unwrap();
        }
        open.spawn(send(socket.clone(), line));
    }
    while let Some(done) = open.join_next().await {
        done.unwrap();
    }
    server.close().await;

    let fake = format!("{dir}/fake");
    let listener = UnixListener::bind(&fake).unwrap();
    for line in replies {
        let serve = async {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0; 100];
            assert!(stream.read(&mut request).await.unwrap() > 0);
            stream
                .write_all(&js::base64_decode(line["reply"].as_str().unwrap()))
                .await
                .ok();
        };
        let subject = json!({"kind": "ssh"});
        let (got, ()) = tokio::join!(ask_review(&fake, &subject, Duration::from_secs(60), None), serve);
        let got = match got {
            Reviewed::Approved { certainty, reason } => {
                json!({"allowed": true, "certainty": certainty.as_str(), "reason": reason})
            }
            Reviewed::Not { short } => json!({"allowed": false, "short": short}),
        };
        assert_eq!(js::stringify(&got), js::stringify(&line["got"]), "{line}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}
