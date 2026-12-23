//! Layer 3 of the plan: a log that one version wrote is read and followed by the other, over a rotation too.

mod common;

use common::{Node, World};
use ksp_base::js::{self, path};
use ksp_base::{Object, audit};
use ksp_wire::log_follow::{From, start_follower};
use serde_json::{Value, json};
use std::sync::mpsc;
use std::time::Duration;

fn entry(n: u32) -> Object {
    let entry = json!({
        "ts": "2026-12-22T10:00:00.000Z",
        "kind": "echo",
        "target": "say",
        "status": "allowed",
        "command": format!("say {n} \u{e9} \u{1f600}"),
    });
    entry.as_object().expect("an object").clone()
}

fn number(line: &str) -> Option<u32> {
    let entry = js::parse(line).expect("a line");
    entry["command"].as_str()?.split(' ').nth(1)?.parse().ok()
}

#[test]
#[ignore = "needs Node: KSPROXY_NODE"]
fn node_follows_a_log_that_rust_writes_and_rotates() {
    let world = World::new();
    let file = world.log_file();
    std::fs::create_dir_all(path::dirname(&file)).expect("the folder");
    let mut follower = Node::start(&world, "follow.mjs", &[&file]);
    assert_eq!(follower.line(), "\"ready\"");
    // The lines of the follower, so that a wait for one has an end.
    let (send, lines) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        for _ in 1..=12 {
            send.send(follower.line()).ok();
        }
        follower
    });
    let mut seen = Vec::new();
    let mut see = |upto: usize| {
        while seen.len() < upto {
            let line = lines.recv_timeout(Duration::from_secs(20)).expect("an entry");
            seen.push(number(&line).expect("a number"));
        }
        seen.clone()
    };
    let append = |from: u32, to: u32| {
        for n in from..=to {
            audit::append_audit(&file, &entry(n)).expect("appended");
        }
    };
    append(1, 3);
    see(3);
    // Two rotations, each with lines that the follower may not have read yet.
    for (round, now) in [(0, 1_000), (1, 2_000)] {
        let first = 4 + round * 4;
        append(first, first + 1);
        let moved = audit::rotate_audit(&file, 10, now, |_| {});
        assert!(moved.is_some());
        append(first + 2, first + 3);
        see(usize::try_from(first + 3).expect("small"));
    }
    append(12, 12);
    assert_eq!(see(12), (1..=12).collect::<Vec<u32>>());
    let follower = reader.join().expect("the reader");
    assert_eq!(follower.end(), (String::new(), Some(0)));
}

#[test]
#[ignore = "needs Node: KSPROXY_NODE"]
fn node_shows_a_log_that_rust_wrote() {
    let world = World::new();
    let file = world.log_file();
    std::fs::create_dir_all(path::dirname(&file)).expect("the folder");
    for n in 1..=3 {
        audit::append_audit(&file, &entry(n)).expect("appended");
    }
    let log = Node::start(&world, "cli.mjs", &["log", "--json"]);
    let (shown, code) = log.end();
    assert_eq!(code, Some(0));
    let written = std::fs::read_to_string(&file).expect("the log");
    // The newest first.
    let newest: Vec<&str> = written.lines().rev().collect();
    assert_eq!(shown.lines().collect::<Vec<_>>(), newest);
    assert_eq!(newest.len(), 3);
}

// One step of the writer of Node, done when it returns.
fn step(writer: &mut Node, words: &str) {
    writer.send_line(words);
    assert_eq!(writer.line(), "\"done\"");
}

#[test]
#[ignore = "needs Node: KSPROXY_NODE"]
fn rust_follows_and_reads_a_log_that_node_writes_and_rotates() {
    let world = World::new();
    let file = world.log_file();
    std::fs::create_dir_all(path::dirname(&file)).expect("the folder");
    let mut writer = Node::start(&world, "append.mjs", &[&file]);
    let (send, lines) = mpsc::channel();
    let on_entry = move |entry: Value, _| {
        send.send(number(&js::stringify(&entry)).expect("a number")).ok();
    };
    let interval = Duration::from_millis(20);
    let follower = start_follower(&file, on_entry, From::Offset(0), interval, None).expect("a follower");
    let mut seen = Vec::new();
    let mut see = |upto: usize| {
        while seen.len() < upto {
            seen.push(lines.recv_timeout(Duration::from_secs(20)).expect("an entry"));
        }
        seen.clone()
    };
    for n in 1..=3 {
        step(&mut writer, &format!("append {n}"));
    }
    see(3);
    // Two rotations, each with lines that the follower may not have read yet.
    for first in [4, 8] {
        step(&mut writer, &format!("append {first}"));
        step(&mut writer, &format!("append {}", first + 1));
        step(&mut writer, "rotate");
        step(&mut writer, &format!("append {}", first + 2));
        step(&mut writer, &format!("append {}", first + 3));
        see(usize::try_from(first + 3).expect("small"));
    }
    step(&mut writer, "append 12");
    assert_eq!(see(12), (1..=12).collect::<Vec<u32>>());
    follower.stop(true);
    assert_eq!(writer.end(), (String::new(), Some(0)));
    // The log that is there now, and the two that Node renamed: every line once.
    let folder = path::dirname(&file);
    let mut files: Vec<String> = audit::rotated_logs(&folder)
        .iter()
        .map(|name| path::join(&[&folder, name]))
        .collect();
    assert_eq!(files.len(), 2);
    files.push(file);
    let mut read: Vec<u32> = files
        .iter()
        .flat_map(|file| audit::read_audit_entries(file))
        .map(|(_, line)| number(&line).expect("a number"))
        .collect();
    read.sort_unstable();
    assert_eq!(read, (1..=12).collect::<Vec<u32>>());
}
