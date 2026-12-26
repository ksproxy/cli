//! The brokered calls of test/hidden-forms.test.js (redis and mongodb), through ksp-agent: the escaped redis password
//! and the decoded mongodb password are hidden before any cut, so that a piece of one is never shown.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

#[path = "../../http/tests/brokered_common/mod.rs"]
mod brokered_common;
use brokered_common::{State, answer, answer_within};

use ksp_base::resp::escape_text;
use ksp_base::{Env, js};
use ksp_data::command::CommandKind;
use ksp_data::mongodb::MongodbKind;
use ksp_data::redis::RedisKind;
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const VISIBLE: usize = 262_144;
const AT_LIMIT: &str = "\n[stdout cut at 256 KiB: the rest was left out]\n";
const END_LEFT_OUT: &str = "\n[stdout cut: the stream did not end on its own, so its end was left out]\n";
const STEP: usize = 4;
/// How many bytes of a form come before the visible limit.
const INTO: [usize; 5] = [1, 5, 10, 20, 30];

/// No piece of the form of four characters or more is shown, the whole form included.
fn assert_no_piece(text: &str, form: &str, what: &str) {
    assert!(
        !text.contains(&form[..4]),
        "{what}: the first characters of the form are shown"
    );
}

fn stdout_of(text: &str) -> &str {
    let from = text.find("--- stdout ---\n").expect("a stdout") + 15;
    let end = text[from..]
        .find("\n--- stderr ---")
        .map_or(text.len(), |end| from + end);
    &text[from..end]
}

/// The words of the first command in `got` and its length, once it is whole.
fn command(got: &[u8]) -> Option<(Vec<String>, usize)> {
    let mut at = 0;
    let line = |at: &mut usize| {
        let rest = got.get(*at..)?;
        let end = rest.windows(2).position(|w| w == b"\r\n")?;
        *at += end + 2;
        String::from_utf8(rest[..end].to_vec()).ok()
    };
    let count: usize = line(&mut at)?.strip_prefix('*')?.parse().ok()?;
    let mut words = Vec::new();
    for _ in 0..count {
        let length: usize = line(&mut at)?.strip_prefix('$')?.parse().ok()?;
        words.push(String::from_utf8_lossy(got.get(at..at + length)?).into_owned());
        at += length + 2;
    }
    (at <= got.len()).then_some((words, at))
}

/// A redis server of the test: `AUTH` is taken, and `reply` answers every other command.
async fn redis(reply: impl Fn(&[String]) -> String + Send + Sync + 'static) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let port = listener.local_addr().expect("an address").port();
    let reply = Arc::new(reply);
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let reply = reply.clone();
            tokio::spawn(async move {
                let (mut got, mut piece) = (Vec::new(), [0; 16384]);
                loop {
                    while let Some((words, length)) = command(&got) {
                        got.drain(..length);
                        let answer = if words[0] == "AUTH" {
                            "+OK\r\n".to_owned()
                        } else {
                            reply(&words)
                        };
                        if socket.write_all(answer.as_bytes()).await.is_err() {
                            return;
                        }
                    }
                    match socket.read(&mut piece).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => got.extend_from_slice(&piece[..n]),
                    }
                }
            });
        }
    });
    port
}

fn bulk(text: &str) -> String {
    format!("${}\r\n{text}\r\n", text.len())
}

fn cache(port: u16) -> Value {
    json!({
        "kind": "redis", "name": "cache", "description": "", "allow": ["GET ..."], "host": "127.0.0.1", "port": port,
        "tls": false, "db": 0, "userEnv": null, "passwordEnv": "FORMS_REDIS_PASSWORD", "state": "up",
    })
}

fn password(value: &str) -> Env {
    Env::from([("FORMS_REDIS_PASSWORD".to_owned(), value.to_owned())])
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reply_over_the_read_limit_gives_the_same_answer_whatever_the_length_of_the_password() {
    let port = redis(|_| format!("$400000\r\n{}\r\n", "x".repeat(400_000))).await;
    let state = State::new("redis-big");
    let mut answers = Vec::new();
    for value in ["short-pw-123".to_owned(), format!("long-{}", "p".repeat(4000))] {
        let got = answer(
            Arc::new(RedisKind),
            &cache(port),
            &password(&value),
            &json!("GET big"),
            &state,
        )
        .await;
        answers.push(got);
    }
    assert_eq!(answers[0], answers[1]);
    // The reader stopped: stdout has its line though it is empty, and stderr, the engine's own words, is shown whole.
    let want = [
        "exit code: 1",
        "[stdout cut: the stream did not end on its own, so its end was left out]",
        "narrow it: SCAN with COUNT, or a narrower key pattern",
        "--- stderr ---",
        "the reply is larger than the output limit and was cut off",
    ];
    assert_eq!(answers[0], want.join("\n"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_escaped_password_past_a_limit_is_never_shown_in_part() {
    const PASSWORD: &str = "pw\u{1}\u{2}-R3D1S-forms\u{3}-UNMISTAKABLE";
    let escaped = escape_text(PASSWORD);
    let port = redis(|words| {
        if words[1] == "many" {
            return format!("*7000\r\n{}", bulk(PASSWORD).repeat(7000));
        }
        let lead = words[2].parse().expect("a number");
        format!("*2\r\n{}{}", bulk(&"x".repeat(lead)), bulk(PASSWORD))
    })
    .await;
    let state = State::new("redis-forms");
    let call = async |input: String| {
        answer(
            Arc::new(RedisKind),
            &cache(port),
            &password(PASSWORD),
            &json!(input),
            &state,
        )
        .await
    };

    let many = call("GET many".to_owned()).await;
    assert_no_piece(&many, &escaped, "many");
    // Hidden, the reply is shorter than the visible limit: it shows whole lines only.
    assert!(many.contains(END_LEFT_OUT));
    let shown = stdout_of(&many);
    assert!(shown.starts_with("   1) \"[hidden]\"\n"), "{shown:.40}");
    assert!(
        shown.split('\n').all(|line| line.ends_with(") \"[hidden]\"")),
        "{shown:.40}"
    );

    for into in INTO {
        // The line of the password starts after 1) "x...x", a newline, 2) and a quote: 10 bytes more than the x.
        let text = call(format!("GET once {}", VISIBLE - 10 - into)).await;
        assert_no_piece(&text, &escaped, &format!("{into} bytes in"));
        let end = if into < 9 { &"[hidden]\""[..into] } else { "[hidden]\"" };
        assert!(text.ends_with(&format!("x\"\n2) \"{end}")), "{into} bytes in");
        assert_eq!(text.contains(AT_LIMIT), into < 9, "{into} bytes in");
        assert_eq!(text.contains("[stdout cut"), into < 9, "{into} bytes in");
    }
    assert_no_piece(&state.audit(), &escaped, "the audit log");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_decoded_mongodb_password_past_a_limit_is_never_shown_in_part() {
    const PASSWORD: &str = "Pa55%2Fw0rd-FORMS-UNMISTAKABLE-7f3e";
    const DECODED: &str = "Pa55/w0rd-FORMS-UNMISTAKABLE-7f3e";
    let state = State::new("mongodb");
    let folder = std::env::temp_dir().join(format!("ksp-brokered-mongosh-{}", tmp_names::tag()));
    std::fs::create_dir_all(&folder).expect("a folder");
    let at = |name: &str| folder.join(name).to_str().expect("UTF-8").to_owned();
    // The stand-in for mongosh. Its mode file says "repeat N": N times x, then the decoded password over and over, far
    // past any limit; or "once N": N times x, then the password once.
    let script = format!(
        "#!/bin/sh\nPATH=/usr/bin:/bin\nread -r mode count < '{}'\nhead -c \"$count\" /dev/zero | tr '\\0' x\nif [ \"$mode\" = once ]; then echo '{DECODED}'; else yes '{DECODED}' | tr -d '\\n' | head -c 1048576; fi\nexit 0\n",
        at("mode")
    );
    let program = at("mongosh");
    std::fs::write(&program, script).expect("the program");
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).expect("the mode");
    let target = json!({
        "kind": "mongodb", "name": "orders", "description": "", "allow": ["ping"], "database": "shop",
        "uriEnv": "FORMS_MONGO_URI", "writes": false, "joins": false, "program": program, "state": "up",
    });
    let uri = format!("mongodb://report-user:{PASSWORD}@db1.example.com:27017/?authSource=admin");
    let secrets = Env::from([("FORMS_MONGO_URI".to_owned(), uri)]);
    let input = js::parse(r#"{"command":{"ping":1}}"#).expect("JSON");
    let call = async |mode: String| {
        std::fs::write(at("mode"), mode + "\n").expect("the mode file");
        answer(Arc::new(MongodbKind), &target, &secrets, &input, &state).await
    };

    for lead in (0..DECODED.len()).step_by(STEP) {
        let text = call(format!("repeat {lead}")).await;
        assert_no_piece(&text, DECODED, &format!("lead {lead}"));
        // Hidden, the stream is shorter than the visible limit and has no newline: nothing of it is shown.
        assert!(text.contains(js::trim_end(END_LEFT_OUT)), "lead {lead}: {text:.300}");
        assert!(!text.contains("--- stdout ---"), "lead {lead}");
    }
    for into in INTO {
        let text = call(format!("once {}", VISIBLE - into)).await;
        assert_no_piece(&text, DECODED, &format!("{into} bytes in"));
        let end = if into < 9 { &"[hidden]"[..into] } else { "[hidden]" };
        assert!(text.ends_with(&format!("x{end}")), "{into} bytes in");
        assert_eq!(text.contains(AT_LIMIT), into < 9, "{into} bytes in");
        assert_eq!(text.contains("[stdout cut"), into < 9, "{into} bytes in");
    }
    assert_no_piece(&state.audit(), DECODED, "the audit log");
    std::fs::remove_dir_all(&folder).expect("removed");
}

// In Node the timer that kills is made before the one that sends SIGTERM, so it always comes first: a program that
// answers SIGTERM with an exit code of its own never gets to. Many calls at once, as the two timers race.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_call_that_runs_into_its_time_limit_is_killed() {
    // As many as the limit of open files has room for, beside the other tests of this program.
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: getrlimit writes the two numbers.
    assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &raw mut limit) }, 0);
    let room = usize::try_from(limit.rlim_cur.saturating_sub(96) / 5).unwrap_or(usize::MAX);
    let calls_at_once = room.min(200);
    assert!(calls_at_once >= 20, "too few open files: {}", limit.rlim_cur);
    let target = json!({
        "kind": "command", "name": "slow", "description": "", "program": "/bin/sh",
        "args": ["-c", "trap 'exit 5' TERM; sleep 30 & wait"], "env": {}, "allow": ["go"],
    });
    let state = Arc::new(State::new("command-limit"));
    let mut calls = tokio::task::JoinSet::new();
    for _ in 0..calls_at_once {
        let (state, target) = (state.clone(), target.clone());
        calls.spawn(async move {
            let entry = target.as_object().expect("a target").clone();
            let kind = Arc::new(CommandKind);
            answer_within(1, kind, &target, entry, &Env::new(), &json!("go"), &state).await
        });
    }
    let answers = calls.join_all().await;
    let audit = state.audit();
    let ends: Vec<&str> = audit.lines().filter(|line| line.contains("\"timedOut\"")).collect();
    assert_eq!(ends.len(), calls_at_once, "{}", answers[0]);
    let other: Vec<&&str> = ends
        .iter()
        .filter(|line| !line.contains("\"exitCode\":null") || !line.contains("\"timedOut\":true"))
        .collect();
    assert!(
        other.is_empty(),
        "{} of {calls_at_once} ended otherwise, as {}",
        other.len(),
        other[0]
    );
}
