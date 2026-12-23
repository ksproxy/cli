//! src/kinds/ssh/connection-words.js: the recorded answers, the cases of test/ssh-connection-words.test.js and random
//! connections (random/make-words.mjs).

use ksp_base::{answers, js};
use ksp_ssh::connection_words::{ConnectionMask, Name, connection_names};
use serde_json::{Value, json};

mod common;
use common::{lines, none_differ, random_files, text, texts};

fn names(connection: &Value) -> Value {
    let found = connection_names(
        text(&connection["host"]),
        &texts(&connection["extra"]),
        &texts(&connection["options"]),
    );
    let word = |name| match name {
        Name::Host => "host",
        Name::User => "user",
        Name::Port => "port",
    };
    found
        .into_iter()
        .map(|(text, name)| json!([text, word(name)]))
        .collect()
}

fn mask(connection: &Value) -> ConnectionMask {
    ConnectionMask::new(
        text(&connection["host"]),
        &texts(&connection["extra"]),
        &texts(&connection["options"]),
    )
}

fn example() -> ConnectionMask {
    mask(&json!({
        "host": "deploy@Web1.Example.com",
        "extra": [
            "-p", "2222", "-l", "alice", "-J", "jumper@bastion1.example.com:2200,hop2.example.com",
            "-L", "127.0.0.1:5000:db1.example.com:5432", "-Z", "ignored",
        ],
        "options": [
            "ProxyJump=proxyuser@gate1.example.com", "ProxyCommand ssh -W %h:%p bastion9", "ServerAliveInterval=30",
            "Port=2022", "User=carol",
        ],
    }))
}

#[test]
fn connection_names_answers_as_node() {
    answers::check("kinds.ssh.connection-words", "connectionNames", |a| Ok(names(&a[0])));
}

#[test]
fn a_line_that_names_the_connection_shows_none_of_it() {
    let line = "Warning: Permanently added 'web1.example.com' (ED25519) to the list of known hosts. deploy@WEB1.example.com:2222 via bastion1.example.com port 2200, alice, jumper, gate1.example.com proxyuser carol bastion9 hop2.example.com db1.example.com 5432 2022 from 192.0.2.5 and 2001:db8::1 and ::ffff:192.0.2.9";
    let shown = example().apply(line);
    for word in [
        "web1",
        "example.com",
        "deploy",
        "alice",
        "jumper",
        "proxyuser",
        "carol",
        "bastion",
        "gate1",
        "hop2",
        "db1",
        "2222",
        "2200",
        "5432",
        "2022",
        "192.0.2",
        "2001",
        "ffff",
    ] {
        assert!(!js::lower(&shown).contains(word), "{word} in {shown}");
    }
    for word in ["[host]", "[user]", "[port]", "[address]"] {
        assert!(shown.contains(word), "{word} in {shown}");
    }
    assert!(shown.starts_with("Warning: Permanently added '[host]' (ED25519) to the list of known hosts."));
}

#[test]
fn a_line_without_them_stays_a_port_is_a_whole_number_and_the_longest_name_goes_first() {
    let mask_of = example();
    for line in ["Timeout, server not responding", "sent 12222 bytes, 2222x"] {
        assert_eq!(mask_of.apply(line), line);
    }
    let nested = mask(&json!({ "host": "ab", "extra": ["-J", "ab.example.com"] }));
    assert_eq!(nested.apply("ab.example.com and ab"), "[host] and [host]");
    assert_eq!(nested.apply("42"), "42");
}

#[test]
fn random_connections_answer_as_node() {
    let (mut count, mut wrong) = (0, Vec::new());
    for case in random_files("words").iter().flat_map(|file| lines(file)) {
        count += 1;
        let got = (names(&case), mask(&case).apply(text(&case["text"])));
        if js::stringify(&got.0) != js::stringify(&case["names"]) || got.1 != text(&case["shown"]) {
            wrong.push(format!("{}\n  Rust: {got:?}", js::stringify(&case)));
        }
    }
    none_differ(count, &wrong);
    assert!(count > 1000, "too few: {count}");
}
