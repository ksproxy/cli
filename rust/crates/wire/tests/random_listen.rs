//! Random requests to the network listener, whole and broken, in pieces, against the answers of Node
//! (`tests/random/listen.mjs`).

mod common;

use ksp_base::{Env, paths, time};
use ksp_wire::listen::{Address, Handle, Limits, ListenOptions, Listener, Served};
use ksp_wire::token::new_token;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::task::JoinSet;
use tokio::time::timeout;

// What `handleMessage` of src/mcp.js answers to the messages of the generator.
fn answer(message: &Value) -> Option<Value> {
    let failed = |id: Value, code: i64, text: String| {
        Some(json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": text}}))
    };
    let id = message
        .get("id")
        .filter(|id| id.is_string() || id.is_number() || id.is_null());
    let invalid = || failed(id.cloned().unwrap_or_default(), -32600, "Invalid Request".into());
    let has = |key: &str| message.get(key).is_some();
    if message["jsonrpc"] != "2.0" || (has("id") && id.is_none()) {
        return invalid();
    }
    if !has("method") && (has("result") || has("error")) {
        return None;
    }
    let Some(method) = message["method"].as_str() else {
        return invalid();
    };
    let id = id?.clone();
    if method == "ping" {
        return Some(json!({"jsonrpc": "2.0", "id": id, "result": {}}));
    }
    failed(id, -32601, format!("Method not found: {method}"))
}

fn without_dates(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("Date: ") {
        out += before;
        rest = after.split_once("\r\n").map_or("", |(_, rest)| rest);
    }
    out + rest
}

fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&byte| char::from(byte)).collect()
}

const REFUSED: &str = "HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n";

// The same bytes, but for three things of DIFFERENCES.md: Node ends the connection when what is broken came with
// a head that got 417, it loses what came in one piece with a request with an Upgrade, and it calls a line that is both
// too long and broken broken.
fn is_same(text: &str, wanted: &str, got: &str) -> bool {
    let after_417 = || wanted.contains(" 417 ") && got.starts_with(wanted);
    let after_upgrade = || text.to_ascii_lowercase().contains("upgrade: websocket") && got.starts_with(wanted);
    let too_long = "HTTP/1.1 431 Request Header Fields Too Large\r\nConnection: close\r\n\r\n";
    let both = || text.len() > 16_000 && wanted == REFUSED && got == too_long;
    got == wanted || after_417() || after_upgrade() || both()
}

// Sends the pieces as the generator did. Gives what came, and whether the connection was reset after it: a piece that is
// sent after the server has closed is answered so.
async fn ask(port: u16, pieces: Vec<Vec<u8>>, wanted: usize) -> (Vec<u8>, bool) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    stream.set_nodelay(true).unwrap();
    for (i, piece) in pieces.iter().enumerate() {
        if i > 0 {
            tokio::time::sleep(Duration::from_millis(4)).await;
        }
        if stream.write_all(piece).await.is_err() {
            break;
        }
    }
    let mut got = Vec::new();
    // Its side ends once all came that should, or nothing for a while.
    while got.len() < wanted {
        match timeout(Duration::from_millis(1500), stream.read_buf(&mut got)).await {
            Ok(Ok(0)) => return (got, false),
            Ok(Err(_)) => return (got, true),
            Ok(Ok(_)) => {}
            Err(_) => break,
        }
    }
    stream.shutdown().await.ok();
    let reset = stream.read_to_end(&mut got).await.is_err();
    (got, reset)
}

#[tokio::test(flavor = "multi_thread")]
async fn random_requests_are_answered_as_node_answers_them() {
    let root = fs::canonicalize("/tmp").unwrap();
    let dir = format!("{}/kw-listen-{}", root.display(), paths::random_hex(4).unwrap());
    let env = Env::from([("KSPROXY_STATE_DIR".into(), dir.clone())]);
    let token = new_token(&env, time::now_ms()).unwrap();
    let handle: Handle = Arc::new(|handed| Box::pin(async move { answer(&handed.message) }));
    let served = Served {
        env: Arc::new(env.clone()),
        only: None,
    };
    let listener = Listener::start(ListenOptions {
        addresses: vec![Address {
            host: "127.0.0.1".into(),
            port: 0,
        }],
        tls: None,
        projects: HashMap::from([(None, served.clone()), (Some("shop".into()), served)]),
        counts: None,
        key_file: None,
        env,
        handle,
        on_event: Arc::new(|_| Ok(())),
        now: Arc::new(time::now_ms),
        limits: Limits {
            max_connections: 5000,
            max_per_address: 5000,
            max_calls: 5000,
            wrong_max: usize::MAX,
            max_body: 300,
            ..Limits::default()
        },
    })
    .await
    .unwrap();
    let port = listener.bound()[0].rsplit_once(':').unwrap().1.to_owned();
    assert_eq!(port.len(), 5);
    let mut asked = JoinSet::new();
    let (mut same, mut resets, mut lost, mut other) = (0, 0, 0, Vec::new());
    let mut count = |(text, late, wanted, got, reset): (String, bool, String, String, bool)| {
        resets += usize::from(reset);
        if is_same(&text, &wanted, &got) {
            same += 1;
        } else if reset && late && wanted.starts_with(&got) {
            // macOS can throw away what was not read yet when the reset comes.
            lost += 1;
        } else {
            other.push((text, wanted, got));
        }
    };
    let signs = "T".repeat(token.as_str().len());
    for line in common::random_lines("listen") {
        let real = |key: &str| {
            let text = line[key].as_str().unwrap();
            text.replace(&signs, token.as_str()).replace("PPPPP", &port)
        };
        let (text, wanted) = (real("text"), real("got"));
        let bytes: Vec<u8> = text.chars().map(|c| u8::try_from(u32::from(c)).unwrap()).collect();
        let mut cuts: Vec<usize> = line["cuts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|cut| cut.as_u64().unwrap() as usize)
            .collect();
        cuts.push(bytes.len());
        let mut from = 0;
        let mut pieces = Vec::new();
        for cut in cuts {
            pieces.push(bytes[from..cut].to_vec());
            from = cut;
        }
        pieces.retain(|piece| !piece.is_empty());
        let port = port.parse().unwrap();
        // Pieces that may come after an answer that closes.
        let late = pieces.len() > 1 && wanted.contains("\r\nConnection: close\r\n");
        // With the dates, which the file leaves out: an answer has one unless it is a status alone.
        let alone = "\r\nConnection: close\r\n\r\n";
        let answers = wanted.split("HTTP/1.1 ").skip(1);
        let dates = answers.filter(|text| {
            !text.starts_with("100") && text.split_once("\r\n").is_none_or(|(_, rest)| rest != &alone[2..])
        });
        let dates = dates.count() * "Date: Thu, 01 Jan 1970 00:00:00 GMT\r\n".len();
        asked.spawn(async move {
            let (got, reset) = ask(port, pieces, wanted.len() + dates).await;
            (text, late, wanted, without_dates(&latin1(&got)), reset)
        });
        if asked.len() >= 100 {
            count(asked.join_next().await.unwrap().unwrap());
        }
    }
    while let Some(done) = asked.join_next().await {
        count(done.unwrap());
    }
    listener.close().await;
    fs::remove_dir_all(dir).unwrap();
    for (text, wanted, got) in other.iter().take(25) {
        let short = |text: &str| {
            text.chars()
                .take(700)
                .collect::<String>()
                .replace(token.as_str(), "TOKEN")
        };
        println!("--- {:?}\nnode {:?}\nrust {:?}", short(text), short(wanted), short(got));
    }
    let counts = format!(
        "{same} equal, {resets} resets, {lost} answers lost, {} others",
        other.len()
    );
    // Past the capture of the test, so that the log of a run on macOS says how many were lost.
    writeln!(std::io::stderr(), "random_listen: {counts}").unwrap();
    assert!(other.is_empty(), "{counts}");
    let most = if cfg!(target_os = "macos") { 1500 } else { 0 };
    assert!(same > 10_000 && lost <= most, "{counts}");
}
