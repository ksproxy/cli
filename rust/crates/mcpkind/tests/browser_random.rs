//! What Node makes of random answers of a browser and of a token address (random/browser.mjs), made again.
//! `KSP_RANDOM_BROWSER=FILE` runs another file.

use flate2::read::GzDecoder;
use ksp_base::js;
use ksp_base::traits::{Boxed, Stop, Turn, Typed};
use ksp_mcpkind::browser_login::{AnswerWait, Authorize, Listener, authorize_address, listen_for_answer, read_tokens};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::watch;

const STATE: &str = "S-tate_1";
const ISSUER: &str = "http://127.0.0.1:1/i";
const NOW: i64 = 1_796_378_400_000;

/// A question that is answered once with this text; the next one says the stop.
struct Once {
    typed: Option<String>,
    stop: watch::Sender<bool>,
    again: bool,
}

impl Turn for Once {
    fn ask<'a>(&'a mut self, _: &'a str, _: Option<Stop>) -> Boxed<'a, Typed> {
        let typed = match self.typed.take() {
            Some(text) => Typed::Text(text),
            None => {
                self.again = true;
                self.stop.send_replace(true);
                Typed::Cancelled
            }
        };
        Box::pin(async move { typed })
    }

    fn note(&mut self, _: &str) {}

    fn ended(&self) -> bool {
        false
    }
}

fn answered(got: Result<String, String>) -> Value {
    match got {
        Ok(code) => json!({ "code": code }),
        Err(error) => json!({ "error": error }),
    }
}

fn expected(iss_required: bool, stop: Stop) -> AnswerWait<'static> {
    AnswerWait {
        state: STATE,
        issuer: ISSUER,
        iss_required,
        label: "",
        stop: Some(stop),
        wait: Duration::from_secs(30),
        hidden: &[],
    }
}

async fn pasted(typed: &str, iss_required: bool) -> Value {
    let mut listener = listen_for_answer(0).await.expect("a listener");
    let port = js::url::parse(listener.redirect_uri()).unwrap().port();
    let (stopper, stop) = watch::channel(false);
    let mut turn = Once {
        typed: Some(typed.replace("{P}", &port)),
        stop: stopper,
        again: false,
    };
    // The stop of the second question ends the wait: the text was not the answer.
    let got = listener.wait(&expected(iss_required, stop), Some(&mut turn)).await;
    listener.close().await;
    if turn.again { Value::Null } else { answered(got) }
}

/// The answer of the login to a request with this target, or null when it got no 200.
async fn target(listener: &mut Listener, target: &str, iss_required: bool) -> Value {
    let port = js::url::parse(listener.redirect_uri()).unwrap().port();
    let (stopper, stop) = watch::channel(false);
    let with = expected(iss_required, stop);
    let asked = async {
        let mut socket = tokio::net::TcpStream::connect(format!("127.0.0.1:{port}"))
            .await
            .unwrap();
        let text = target.replace("{P}", &port);
        let request = format!("GET {text} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
        socket.write_all(request.as_bytes()).await.unwrap();
        let mut read = Vec::new();
        socket.read_to_end(&mut read).await.ok();
        let ok = read.starts_with(b"HTTP/1.1 200");
        if !ok {
            stopper.send_replace(true);
        }
        ok
    };
    let (got, ok) = tokio::join!(listener.wait(&with, None), asked);
    if ok { answered(got) } else { Value::Null }
}

#[tokio::test]
async fn random_answers_are_read_as_node_reads_them() {
    let committed = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/random/browser.jsonl.gz");
    let path = std::env::var("KSP_RANDOM_BROWSER").unwrap_or_else(|_| committed.to_owned());
    let file = std::fs::File::open(&path).expect("the file of random answers");
    let (mut count, mut differences, mut stricter) = (0, Vec::new(), 0);
    let mut listener = listen_for_answer(0).await.expect("a listener");
    for line in BufReader::new(GzDecoder::new(file)).lines() {
        // Half a surrogate pair cannot be in these texts: each piece is whole.
        let case = js::parse(&line.expect("a line")).expect("JSON");
        let (args, wanted) = (&case[1], &case[2]);
        let text = |i: usize| args[i].as_str().expect("a text");
        let flag = |i: usize| args[i].as_bool().expect("a flag");
        let name = case[0].as_str().expect("a name");
        let got: Value = match name {
            "pasted" => pasted(text(0), flag(1)).await,
            "target" => target(&mut listener, text(0), flag(1)).await,
            "readTokens" => {
                let hidden: Vec<String> = args[1]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_str().unwrap().to_owned())
                    .collect();
                match read_tokens(args[0].as_object(), NOW, &hidden) {
                    Err(error) => json!({ "error": error }),
                    Ok(t) => {
                        json!({ "tokens": { "accessToken": t.access_token, "refreshToken": t.refresh_token, "expiresAt": t.expires_at, "scope": t.scope } })
                    }
                }
            }
            _ => {
                let given = &args[0];
                let of = |key: &str| given[key].as_str().unwrap();
                let scopes: Vec<String> = given["scopes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_str().unwrap().to_owned())
                    .collect();
                let with = Authorize {
                    authorization: of("authorization"),
                    client_id: of("clientId"),
                    redirect_uri: of("redirectUri"),
                    challenge: of("challenge"),
                    state: of("state"),
                    resource: of("resource"),
                    scopes: &scopes,
                };
                authorize_address(&with).map_or(Value::Null, Into::into)
            }
        };
        count += 1;
        // The one difference: a request line with a sign that hyper does not read, which Node does. A browser writes such
        // a sign as %XX, and Rust is the stricter one.
        let unread = name == "target" && got.is_null() && text(0).contains(['<', '>']);
        stricter += usize::from(unread && !wanted.is_null());
        if !unread && js::stringify(&got) != js::stringify(wanted) {
            differences.push(format!("{}\n  Rust {}", js::stringify(&case), js::stringify(&got)));
        }
    }
    let shown: Vec<&str> = differences.iter().take(8).map(String::as_str).collect();
    assert!(
        differences.is_empty(),
        "{} of {count} differ:\n{}",
        differences.len(),
        shown.join("\n")
    );
    assert!(count >= 10_000, "{count}");
    eprintln!("{count} compared, {stricter} request lines that only Node reads");
}
