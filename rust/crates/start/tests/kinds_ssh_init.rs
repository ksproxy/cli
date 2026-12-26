//! The sessions of test/ssh-init-start.test.js: `start` with ssh targets that have `init`, whose check runs when a
//! connection opens.

#[path = "support/compare.rs"]
mod compare;
#[path = "support/fake.rs"]
mod fake;
#[path = "support/kinds.rs"]
mod kinds;
#[path = "support/session.rs"]
mod session;
mod support;

use std::sync::Mutex;
use std::time::{Duration, Instant};

use compare::{Call, Script, compare};
use kinds::{all, call, inventory, ready, rows, stop, until};
use ksp_base::{js, paths};
use ksp_start::signals::Signal;
use ksp_wire::control::{Asked, Message};
use serde_json::json;
use session::{World, run};

const JUMP: &str = "ssh deploy@192.0.2.20";
const PREFIX: &str = "ssh -T -e none -o BatchMode=yes -o ConnectTimeout=10 deploy@192.0.2.20 --";
const WHY: &str = "init failed with code 1: sudo: a password is required";

// A stand-in ssh in front of that of the ssh crate, for the check of init (`-F /dev/null`) and a call (`-F FILE`): each
// keeps its words and standard input. A check of the host in the file `fail` fails, one of the host in `stall` hangs.
fn world(extra: &[(&str, &str)]) -> World {
    let mut world = World::new(&json!({}));
    inventory(
        &world,
        &json!({ "targets": { "ssh": [
            { "name": "web1", "host": "web1.example.com", "init": ["sudo su", "cd /var/log"], "allow": ["grep ...", "uptime"] },
            { "name": "web2", "host": "web2.example.com", "init": ["sudo su"], "allow": ["uptime"] },
            { "name": "web3", "host": "web3.example.com", "jumps": [JUMP], "init": ["sudo su"], "allow": ["uptime"] },
        ] } }),
    );
    let real = world.env["KSPROXY_SSH"].clone();
    let dir = world.folder.at("ran");
    std::fs::create_dir_all(&dir).expect("made");
    std::fs::write(world.folder.at("fail"), "web2.example.com").expect("written");
    std::fs::write(world.folder.at("said"), "sudo: a password is required\n").expect("written");
    let at = |name: &str| world.folder.at(name);
    let script = world.folder.script(
        "init-ssh",
        &format!(
            r#"#!/bin/sh
[ "$1" = -F ] || exec '{real}' "$@"
for word; do host=$before before=$word; done
n=1; while ! mkdir '{dir}'/$n 2>/dev/null; do n=$((n+1)); done
printf '%s\n' "$@" > '{dir}'/$n/words
input=$(cat)
printf '%s' "$input" > '{dir}'/$n/stdin
if [ "$2" != /dev/null ]; then
  while [ "$1" != -- ]; do shift; done
  shift
  printf 'ran web1 %s\n' "$*"
  exit 0
fi
host=$(sed -n "$(($#-1))p" '{dir}'/$n/words)
[ "$host" != "$(cat '{stall}' 2>/dev/null)" ] || {{ echo $$ > '{waiting}'; exec sleep 60; }}
[ "$host" != "$(cat '{fail}' 2>/dev/null)" ] || {{ cat '{said}' >&2; exit 1; }}
echo ksproxy-init-ok
"#,
            stall = at("stall"),
            waiting = at("waiting"),
            fail = at("fail"),
            said = at("said"),
        ),
    );
    world.env.insert("KSPROXY_SSH".into(), script);
    for (name, value) in [("NO_COLOR", "1"), ("KSPROXY_FAKE_PROCESS", "while :; do sleep 1; done")]
        .iter()
        .chain(extra)
    {
        world.env.insert((*name).to_owned(), (*value).to_owned());
    }
    world
}

/// One run of a check or a call: its words and its standard input, which the shell gives without its last newline.
struct Ran {
    words: Vec<String>,
    stdin: String,
}

fn ran(world: &World) -> Vec<Ran> {
    let dir = world.folder.at("ran");
    let read = |n: usize, name: &str| std::fs::read_to_string(format!("{dir}/{n}/{name}"));
    (1..)
        .map_while(|n| {
            let words = read(n, "words").ok()?.lines().map(str::to_owned).collect();
            Some(Ran {
                words,
                stdin: read(n, "stdin").unwrap_or_default(),
            })
        })
        .collect()
}

fn checks(world: &World, host: &str) -> Vec<Ran> {
    let is_check = |one: &Ran| {
        one.words.get(1).is_some_and(|word| word == "/dev/null")
            && one.words.len() > 1
            && one.words[one.words.len() - 2] == host
    };
    ran(world).into_iter().filter(is_check).collect()
}

fn last(words: &[String], count: usize) -> Vec<&str> {
    words[words.len() - count..].iter().map(String::as_str).collect()
}

fn has(lines: &[String], wanted: &str) {
    assert!(lines.iter().any(|line| line == wanted), "{wanted}: {lines:?}");
}

async fn reconnect(world: &World, name: &str) -> (Asked, Vec<String>) {
    let socket = paths::control_socket_path(&world.env).expect("a socket");
    crate::session::control_up(&socket).await;
    let said = Mutex::new(Vec::new());
    let end = ksp_wire::control::ask_control(&socket, name, |message| {
        if let Message::Line(text) | Message::Error(text) = message {
            said.lock().expect("a lock").push(text);
        }
        true
    })
    .await;
    (end, said.into_inner().expect("a lock"))
}

fn names(world: &World) -> Vec<String> {
    let session = world.session().expect("a session");
    let targets = session["targets"].as_array().expect("targets");
    let mut names: Vec<String> = targets
        .iter()
        .filter_map(|t| t["name"].as_str().map(str::to_owned))
        .collect();
    names.sort();
    names
}

// The pid of a shared connection of the stand-in, from its socket file.
fn pid_of(world: &World, name: &str) -> i32 {
    let text = std::fs::read_to_string(world.state(&format!("s/ssh-{name}"))).expect("a socket");
    js::trim(&text).parse().expect("a pid")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_opens_after_its_check_a_failed_check_skips_it_and_a_call_goes_through_init() {
    let world = world(&[]);
    let env = world.env.clone();
    let running = run(&env, all(), |_| {});
    ready(&running).await;
    let lines = rows(&running.err.text());
    has(&lines, "ssh UP web1 2 rules");
    has(&lines, "ssh UP web3 1 rule");
    has(&lines, &format!("ssh SKIPPED web2 {WHY}"));
    let check = &checks(&world, "web1.example.com")[0];
    assert_eq!(last(&check.words, 4), ["-T", "--", "web1.example.com", "sudo su"]);
    assert_eq!(check.stdin, "cd /var/log && echo ksproxy-init-ok");
    let jumped = &checks(&world, "web3.example.com")[0];
    let through = format!("{PREFIX} sudo su");
    assert_eq!(
        last(&jumped.words, 4),
        ["-T", "--", "web3.example.com", through.as_str()]
    );
    assert_eq!(jumped.stdin, "echo ksproxy-init-ok");
    assert_eq!(checks(&world, "web2.example.com").len(), 1);
    // web2 is closed again.
    assert!(!std::path::Path::new(&world.state("s/ssh-web2")).exists());
    let session = world.session().expect("a session");
    assert_eq!(names(&world), ["web1", "web3"]);
    assert_eq!(session["targets"][0]["init"], json!(["sudo su", "cd /var/log"]));
    let notes = std::fs::read_to_string(world.state("session/AGENT.md")).expect("the notes");
    assert!(
        notes.contains("- Your command runs in a shell that the user set up for this server"),
        "{notes}"
    );

    let ask = async |server: &str, command: &str| {
        call(&env, "ssh_exec", json!({ "server": server, "command": command })).await
    };
    assert_eq!(
        ask("web1", "grep -c error app.log").await,
        (false, "exit code: 0\n--- stdout ---\nran web1 sudo su".to_owned())
    );
    let sent = ran(&world).pop().expect("the call");
    assert_eq!(last(&sent.words, 3), ["web1", "--", "sudo su"]);
    assert_eq!(sent.stdin, "cd /var/log && grep -c error app.log");

    // The agent sees neither the entries nor the reason of the failed check.
    let listed = call(&env, "list_targets", json!({})).await.1;
    let (is_error, refused) = ask("web2", "uptime").await;
    assert!(is_error, "{refused}");
    for text in [listed, refused, notes] {
        for word in ["sudo", "/var/log", "password", "init failed"] {
            assert!(!text.contains(word), "{word} in {text}");
        }
    }
    let pid = pid_of(&world, "web1");
    stop(running).await;
    until("the connection of web1 to end", || ksp_base::session::pid_gone(pid)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reconnect_runs_the_check_again_up_or_skipped_with_the_reason() {
    let world = world(&[]);
    let running = run(&world.env, all(), |_| {});
    ready(&running).await;
    let count = |name: &str| checks(&world, &format!("{name}.example.com")).len();
    assert_eq!(count("web1"), 1);
    let up = |name: &str| (Asked::End(true), vec![format!("ssh {name} UP")]);
    let skipped = |name: &str| (Asked::End(false), vec![format!("ssh {name} SKIPPED {WHY}")]);
    assert_eq!(reconnect(&world, "web1").await, up("web1"));
    assert_eq!(count("web1"), 2);
    assert_eq!(reconnect(&world, "web2").await, skipped("web2"));
    assert_eq!(count("web2"), 2);
    assert!(!std::path::Path::new(&world.state("s/ssh-web2")).exists());
    let fail = world.folder.at("fail");
    std::fs::write(&fail, "web1.example.com").expect("written");
    assert_eq!(reconnect(&world, "web1").await, skipped("web1"));
    std::fs::remove_file(&fail).expect("removed");
    assert_eq!(reconnect(&world, "web2").await, up("web2"));
    assert_eq!(count("web2"), 3);
    assert_eq!(names(&world), ["web2", "web3"]);
    stop(running).await;
}

// The text of the server: an escape character and a right-to-left override.
const RAW: &str = "\u{1b}[31msudo: no\u{202e}\n";
const SHOWN: &str = "init failed with code 1: \\u001b[31msudo: no\\u202e";

#[tokio::test(flavor = "multi_thread")]
async fn the_text_of_the_server_in_a_failed_check_is_cleaned_at_the_start_and_at_a_reconnect() {
    let world = world(&[]);
    std::fs::write(world.folder.at("said"), RAW).expect("written");
    let running = run(&world.env, all(), |_| {});
    ready(&running).await;
    let cleaned = |text: &str| {
        let line = text
            .lines()
            .find(|line| line.contains("web2") && line.contains("SKIPPED"))
            .expect(text);
        assert!(line.contains(SHOWN), "{line:?}");
        assert!(!line.contains('\u{1b}') && !line.contains('\u{202e}'), "{line:?}");
    };
    cleaned(&running.err.text());
    let before = running.err.text().len();
    let (end, said) = reconnect(&world, "web2").await;
    assert_eq!(end, Asked::End(false));
    // The message of the control socket holds the text as it is, as that of Node does; `ksproxy reconnect` cleans it.
    assert_eq!(said.len(), 1, "{said:?}");
    until("the line of start", || running.err.text()[before..].contains("SKIPPED")).await;
    cleaned(&running.err.text()[before..]);
    stop(running).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_while_the_check_of_init_waits_ends_start_at_once_and_closes_the_connection() {
    let world = world(&[]);
    std::fs::write(world.folder.at("stall"), "web1.example.com").expect("written");
    let running = run(&world.env, all(), |_| {});
    let waiting = world.folder.at("waiting");
    until("the check of web1 to wait", || std::path::Path::new(&waiting).exists()).await;
    let pid = pid_of(&world, "web1");
    let began = Instant::now();
    let (code, _, err) = running.stop().await;
    assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
    assert_eq!(code, Ok(0), "{err}");
    has(&rows(&err), "ssh web1 SKIPPED stopped");
    assert!(!std::path::Path::new(&world.state("s/ssh-web1")).exists());
    assert!(
        checks(&world, "web2.example.com").is_empty(),
        "nothing more opens after the stop"
    );
    until("the connection to end", || ksp_base::session::pid_gone(pid)).await;
    let check: i32 = js::trim(&std::fs::read_to_string(&waiting).expect("a pid"))
        .parse()
        .expect("a pid");
    until("the check to end", || ksp_base::session::pid_gone(check)).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Node: KSPROXY_NODE"]
async fn a_session_with_init_is_that_of_node() {
    let (ours, theirs) = (world(&[]), world(&[]));
    for side in [&ours, &theirs] {
        std::fs::write(side.folder.at("said"), RAW).expect("written");
    }
    let script = Script {
        format: None,
        calls: Vec::<Call>::new(),
        reconnects: ["web1", "web2"].map(str::to_owned).into(),
        stop: Signal::Interrupt,
    };
    compare(&ours, &theirs, &script).await;
}
