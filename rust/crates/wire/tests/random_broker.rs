//! Random requests to the call server and random answers to `ask_call`, against Node (`tests/random/broker.mjs`).

mod common;

use ksp_base::broker::{Answer, call_failed};
use ksp_base::traits::CallOptions;
use ksp_base::{js, paths};
use ksp_wire::broker::{ACK_LINE, CallServerOptions, GO_MARGIN, Handle, ask_call, start_call_server};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};

fn bytes_of(pieces: &Value) -> Vec<Vec<u8>> {
    pieces
        .as_array()
        .unwrap()
        .iter()
        .map(|piece| js::base64_decode(piece.as_str().unwrap()))
        .collect()
}

async fn send(socket: String, line: Value) {
    let mut stream = UnixStream::connect(socket).await.unwrap();
    let (mut reader, mut writer) = stream.split();
    let write = async {
        for piece in bytes_of(&line["send"]) {
            // A server that has enough closes.
            writer.write_all(&piece).await.ok();
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
        if line["end"] == true {
            writer.shutdown().await.ok();
        }
    };
    let mut got = Vec::new();
    let read = async { reader.read_to_end(&mut got).await.ok() };
    tokio::join!(write, read);
    assert_eq!(String::from_utf8(got).unwrap(), line["got"], "{}", js::stringify(&line));
}

async fn answered(socket: String, line: Value) {
    let listener = UnixListener::bind(&socket).unwrap();
    let session = async {
        let (mut stream, _) = listener.accept().await.unwrap();
        while stream.read_u8().await.unwrap() != b'\n' {}
        for piece in bytes_of(&line["answer"]) {
            stream.write_all(&piece).await.ok();
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        stream.shutdown().await.ok();
        let mut after = String::new();
        stream.read_to_string(&mut after).await.unwrap();
        after
    };
    let request = json!({"kind": "postgres", "name": "db1", "input": "x", "timeoutSeconds": 5});
    let options = CallOptions {
        word: line["word"].as_str(),
        acks: line["acks"] == true,
        leave: None,
    };
    let (got, after) = tokio::join!(ask_call(&socket, &request, Duration::from_secs(60), options), session);
    assert_eq!(after, line["after"], "{}", js::stringify(&line));

    let mut shown = json!({"text": got.answer.text, "isError": got.answer.is_error});
    let mut expected = line["got"].clone();
    // DIFFERENCES.md: an acknowledgement that is cut got no GO, so nobody ran the call, and it is marked.
    let text = bytes_of(&line["answer"]).concat();
    if line["acks"] == true && !text.is_empty() && text.len() < ACK_LINE.len() && ACK_LINE.as_bytes().starts_with(&text)
    {
        assert_eq!(expected.get("notSent"), None);
        expected["notSent"] = json!({"reason": call_failed::BAD_REPLY, "short": "session did not answer"});
    }
    if let Some(not_sent) = got.not_sent {
        shown["notSent"] = json!({"reason": not_sent.reason, "short": not_sent.short});
    }
    assert_eq!(
        js::stringify(&shown),
        js::stringify(&expected),
        "{}",
        js::stringify(&line)
    );
}

#[tokio::test]
async fn random_calls_are_answered_as_node_answers_them() {
    let root = std::fs::canonicalize("/tmp").unwrap();
    let dir = format!("{}/kw-broker-{}", root.display(), paths::random_hex(4).unwrap());
    std::fs::create_dir(&dir).unwrap();
    let socket = format!("{dir}/calls");
    let ran = Arc::new(AtomicU64::new(0));
    let count = ran.clone();
    let handle: Handle = Arc::new(move |call, stop| {
        count.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            assert!(!(call["name"] == "web1" && call["kind"] == "x"), "boom");
            let text = format!("{} {}", js::stringify(&call), *stop.borrow());
            Answer {
                text,
                is_error: call["input"].is_null(),
            }
        })
    });
    let options = CallServerOptions {
        socket: &socket,
        handle,
        // Longer than the pieces of a request take on a slow machine.
        request_timeout: Duration::from_secs(60),
        go_margin: GO_MARGIN,
    };
    let server = start_call_server(options).unwrap();
    let mut open = tokio::task::JoinSet::new();
    let (mut lines, mut runs) = (0, 0);
    for line in common::random_lines("broker") {
        lines += 1;
        // Fewer than the connections of the server.
        while open.len() >= 40 {
            open.join_next().await.unwrap().unwrap();
        }
        if let Some(got) = line.get("got").and_then(Value::as_str) {
            // Answered by the handler, or by its failure.
            runs += u64::from(got.contains(" false\",\"isError\"") || got.contains(call_failed::FAILED));
            open.spawn(send(socket.clone(), line));
        } else {
            open.spawn(answered(format!("{dir}/{lines}"), line));
        }
    }
    while let Some(done) = open.join_next().await {
        done.unwrap();
    }
    // As many calls ran as in Node, and each once.
    assert_eq!(ran.load(Ordering::SeqCst), runs);
    assert!(lines > 5000 && runs > 1000, "{lines} {runs}");
    server.close().await;
    std::fs::remove_dir_all(dir).unwrap();
}
