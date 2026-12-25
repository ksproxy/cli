//! The words of the tunnels (src/kinds/engines/tunnel.js) against the Node version on routes made at random
//! (random/make-tunnels.mjs), and what the tests of the JavaScript say about them beyond the recorded answers.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use ksp_base::{Env, exec, js};
use ksp_ssh::shared::{SharedMasters, TunnelRoute};
use ksp_ssh::tunnel::{TUNNEL_DESTINATION, isolation_args, run_args, stream_args};
use serde_json::{Value, json};

mod common;
use common::{lines, none_differ, object, random_files, run_words, stream_words, text};

#[test]
fn random_routes_answer_as_node() {
    let (mut count, mut given, mut wrong) = (0, 0, Vec::new());
    for case in random_files("tunnels").iter().flat_map(|file| lines(file)) {
        count += 1;
        let raw = js::parse(text(&case["raw"])).expect("JSON");
        let got = if case["f"] == "runArgs" {
            run_words(&raw)
        } else if case["f"] == "socketFor" {
            let env = Env::from([("KSPROXY_STATE_DIR".to_owned(), "/state".to_owned())]);
            SharedMasters::new(env, None)
                .socket_for(text(&raw["host"]))
                .map(Value::from)
        } else {
            stream_words(&raw)
        };
        // A jump that is no text: Node throws the text of its tokenizer, or that of a type error.
        let odd = raw["jumps"]
            .as_array()
            .is_some_and(|list| list.iter().any(|jump| !jump.is_string()));
        let same = match (case.get("want"), &got) {
            (Some(want), Ok(got)) => {
                given += 1;
                want == got
            }
            (None, Err(why)) => odd || case["threw"] == json!(why),
            _ => false,
        };
        if !same {
            wrong.push(format!("{}\n  Rust: {got:?}", js::stringify(&case)));
        }
    }
    println!("{given} with words");
    none_differ(count, &wrong);
    assert!(count > 1000 && given > 300, "{given} of {count}");
}

fn owned(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

const JUMP: &str = "ssh -i .ssh/app_key opsuser@192.0.2.10";

// test/tunnel-run.test.js
#[test]
fn the_message_of_a_word_or_a_jump_that_is_refused_never_holds_it() {
    for jumps in [vec![], owned(&[JUMP])] {
        for bad in " '\";$`\n\t|&><()*?[~\\#!{\r\0é".chars() {
            let word = format!("/srv/shop{bad}x");
            let why = run_args("/s", &jumps, &["sqlite3".into(), word.clone()]).unwrap_err();
            assert!(why.starts_with("every word of a command on a server must be plain") && !why.contains(&word));
        }
    }
    let why = run_args("/s", &owned(&["ssh -J bastion9 web1"]), &owned(&["sqlite3"])).unwrap_err();
    assert!(!why.contains("bastion9"));
    // A stream keeps taking -J.
    assert!(stream_args("/s", &owned(&["ssh -J bastion9 web1"]), "192.0.2.30:5432").is_ok());
    let six = vec!["ssh h".to_owned(); 6];
    let many = "jumps must be a list of 0 to 5 ssh commands";
    assert_eq!(run_args("/s", &six, &owned(&["a"])).unwrap_err(), many);
    assert_eq!(stream_args("/s", &six, "db1:1").unwrap_err(), many);
}

// test/tunnel-run.test.js
#[test]
fn every_word_of_five_nested_jumps_is_plain() {
    let five: Vec<String> = (0..5).map(|i| format!("ssh u{i}@192.0.2.{}", i + 1)).collect();
    let words = run_args("/s", &five, &owned(&["sqlite3", "--version"])).unwrap();
    let nested = words.last().unwrap();
    assert_eq!(nested.split(" -- ").count(), 6);
    assert_eq!(nested.split(" -o BatchMode=yes -o LogLevel=ERROR ").count(), 6);
    assert!(nested.ends_with("-o ConnectTimeout=10 u4@192.0.2.5 -- sqlite3 --version"));
    let plain = |c: char| c.is_ascii_alphanumeric() || " _./:@%+=,-".contains(c);
    assert!(nested.chars().all(plain) && !nested.contains("  "));
    assert_eq!(words[words.len() - 2], TUNNEL_DESTINATION);
    // The options of a stream, with LogLevel=ERROR as the only change.
    let mut own = words[..isolation_args("/s").len() + 2].to_vec();
    let at = own.iter().position(|word| word == "LogLevel=ERROR").unwrap();
    own.drain(at - 1..=at);
    assert_eq!(own, isolation_args("/s"));
}

#[test]
fn a_route_is_read_from_the_checked_field() {
    let route = TunnelRoute::of(&object(&json!({
        "host": "bastion1", "jumps": [JUMP], "identityFile": "secret K", "options": ["Port=2222"],
        "passwordEnv": "P", "expect": "db1:5432", "forward": "reports",
    })));
    let want = TunnelRoute {
        host: "bastion1".into(),
        jumps: owned(&[JUMP]),
        identity_file: Some("secret K".into()),
        options: owned(&["Port=2222"]),
        password_env: Some("P".into()),
        expect: Some("db1:5432".into()),
        forward: Some("reports".into()),
    };
    assert_eq!(route, Ok(want));
    let bare = TunnelRoute {
        host: "bastion1".into(),
        ..TunnelRoute::default()
    };
    assert_eq!(
        TunnelRoute::of(&object(&json!({ "host": "bastion1", "jumps": [] }))),
        Ok(bare)
    );
    for broken in [
        Value::Null,
        json!("ssh h"),
        json!([1]),
        json!(["ssh h", "ssh h", "ssh h", "ssh h", "ssh h", "ssh h"]),
    ] {
        let route = TunnelRoute::of(&object(&json!({ "host": "bastion1", "jumps": broken })));
        assert_eq!(route, Err("jumps must be a list of 0 to 5 ssh commands".into()));
    }
    // A route without its first server is never one to "".
    for (key, broken) in [
        ("host", json!("")),
        ("host", json!(5)),
        ("identityFile", json!(null)),
        ("passwordEnv", json!(["P"])),
    ] {
        let mut route = object(&json!({ "host": "bastion1", "jumps": [] }));
        route.insert(key.into(), broken);
        assert_eq!(TunnelRoute::of(&route), Err(format!("tunnel.{key}: must be text")));
    }
    assert!(TunnelRoute::of(&object(&json!({ "jumps": [] }))).is_err());
    for broken in [json!("Port=1"), json!([1])] {
        let route = object(&json!({ "host": "bastion1", "jumps": [], "options": broken }));
        assert_eq!(
            TunnelRoute::of(&route),
            Err("tunnel.options: must be a list of texts".into())
        );
    }
}

// test/tunnel-route.test.js: the real client of OpenSSH, where there is one. With the options of a stream and a socket
// that does not exist it must fail by itself and connect nowhere.
#[tokio::test]
async fn a_real_ssh_whose_socket_is_gone_reaches_no_host() {
    let places = ["/usr/bin/ssh", "/usr/local/bin/ssh", "/opt/homebrew/bin/ssh"];
    let Some(ssh) = places.into_iter().find(|file| std::fs::metadata(file).is_ok()) else {
        println!("no ssh client on this machine");
        return;
    };
    let dir = std::env::temp_dir().join(format!("ksp-real-{}", tmp_names::tag()));
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.to_str().unwrap();
    let server = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let to = server.local_addr().unwrap().to_string();
    let env =
        Env::from([("PATH", "/usr/bin:/bin"), ("HOME", dir), ("LANG", "C")].map(|(k, v)| (k.to_owned(), v.to_owned())));
    for jumps in [vec![], owned(&["ssh -i .ssh/k opsuser@127.0.0.1"])] {
        let args = stream_args(&format!("{dir}/gone/tnl-00000000"), &jumps, &to).unwrap();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let ran = exec::run(ssh, &args, exec::Options::new(&env)).await;
        assert_eq!(
            (ran.spawn_error.as_deref(), ran.timed_out, ran.exit_code),
            (None, false, Some(255))
        );
        assert!(ran.stdout.is_empty());
    }
    let reached = tokio::time::timeout(std::time::Duration::from_millis(200), server.accept()).await;
    let left = std::fs::read_dir(dir).unwrap().count();
    std::fs::remove_dir_all(dir).unwrap();
    assert!(reached.is_err() && left == 0);
}
