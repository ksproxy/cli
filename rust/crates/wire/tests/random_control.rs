//! Random requests to the control server and random answers to `ask_control`, against Node (`tests/random/control.mjs`).

mod common;

use ksp_base::{js, paths};
use ksp_wire::control::{Asked, Handle, Message, ask_control, start_control_server};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::task::JoinSet;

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
    let server = async {
        let (mut stream, _) = listener.accept().await.unwrap();
        while stream.read_u8().await.unwrap() != b'\n' {}
        for piece in bytes_of(&line["answer"]) {
            stream.write_all(&piece).await.ok();
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    };
    let mut seen = Vec::new();
    let asking = ask_control(&socket, "web1", |message| {
        seen.push(match &message {
            Message::Wait => json!({"wait": "passphrase"}),
            Message::Login(address) => json!({"login": address}),
            Message::Line(text) => json!({"line": text}),
            Message::Error(text) => json!({"error": text}),
            Message::End(_) => panic!("the end is no message"),
        });
        line["stopAt"].is_null() || !matches!(message, Message::Login(_))
    });
    let (result, ()) = tokio::join!(asking, server);
    let result = match result {
        Asked::End(well) => json!({"end": i32::from(!well)}),
        Asked::Closed => json!({"gone": "closed"}),
        Asked::Refused => json!({"gone": "refused"}),
    };
    let mut expected = line["result"].clone();
    // `-0` and `0.0` are the 0 of the shape.
    if expected["end"].as_f64() == Some(0.0) {
        expected["end"] = 0.into();
    }
    assert_eq!(
        js::stringify(&result),
        js::stringify(&expected),
        "{}",
        js::stringify(&line)
    );
    assert_eq!(
        js::stringify(&seen.into()),
        js::stringify(&line["seen"]),
        "{}",
        js::stringify(&line)
    );
}

async fn room(open: &mut JoinSet<()>, most: usize) {
    while open.len() > most {
        open.join_next().await.unwrap().unwrap();
    }
}

#[tokio::test]
async fn random_requests_are_answered_as_node_answers_them() {
    let root = std::fs::canonicalize("/tmp").unwrap();
    let dir = format!("{}/kw-control-{}", root.display(), paths::random_hex(4).unwrap());
    std::fs::create_dir(&dir).unwrap();
    let socket = format!("{dir}/ctl");
    let handle: Handle = Arc::new(|name, send, _| {
        Box::pin(async move {
            send.send(&Message::Line(format!("for {name} é\u{1b}")));
            assert!(!name.starts_with('b'), "boom");
            send.send(&Message::Error("x".repeat(name.len() * 1100)));
            if !name.starts_with('q') {
                send.send(&Message::End(name.len() % 2 == 0));
            }
        })
    });
    let server = start_control_server(&socket, handle, Duration::from_secs(60)).unwrap();
    // Fewer than the 8 connections of the server.
    let (mut sends, mut answers) = (JoinSet::new(), JoinSet::new());
    let lines = common::random_lines("control");
    assert!(lines.len() > 4900);
    for (i, line) in lines.into_iter().enumerate() {
        if line.get("send").is_some() {
            room(&mut sends, 5).await;
            sends.spawn(send(socket.clone(), line));
        } else {
            room(&mut answers, 40).await;
            answers.spawn(answered(format!("{dir}/{i}"), line));
        }
    }
    room(&mut sends, 0).await;
    room(&mut answers, 0).await;
    server.close().await;
    std::fs::remove_dir_all(dir).unwrap();
}
