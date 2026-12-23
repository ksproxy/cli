//! src/ssh-askpass.js: the cases of test/ssh-askpass.test.js.

use ksp_base::{Env, answers, js};
use ksp_ssh::ssh_askpass::{
    ASK_TIME_LIMIT, MAX_ANSWER_BYTES, MAX_ASK_LINE_BYTES, MAX_REPLY_BYTES, ask_once, fits_one_line, main,
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;

#[path = "common/world.rs"]
mod world;
use world::{Gave, Scratch, Soon, gave, helper_program, run};

const QUESTION: &str = "alice@web1's password: ";

fn a_token() -> String {
    "a".repeat(64)
}

/// A socket that answers each connection with the pieces, and keeps every line it got. None: it answers nothing and
/// keeps the connection.
struct Server {
    socket: String,
    lines: Arc<Mutex<Vec<Value>>>,
    _dir: Scratch,
}

fn server(pieces: Option<Vec<String>>) -> Server {
    let dir = Scratch::new();
    let socket = dir.at("ask-sock");
    let listener = UnixListener::bind(&socket).expect("a socket");
    let lines: Arc<Mutex<Vec<Value>>> = Arc::default();
    let kept = lines.clone();
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((stream, _)) = listener.accept().soon().await {
            let mut stream = BufReader::new(stream);
            let mut line = String::new();
            stream.read_line(&mut line).soon().await.expect("a line");
            if !line.is_empty() {
                kept.lock().expect("the lines").push(js::parse(&line).expect("JSON"));
            }
            let Some(pieces) = &pieces else {
                held.push(stream);
                continue;
            };
            for (n, piece) in pieces.iter().enumerate() {
                if n > 0 {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                // The client can have closed it, as it reads no more than it needs.
                stream.write_all(piece.as_bytes()).soon().await.ok();
            }
        }
    });
    Server {
        socket,
        lines,
        _dir: dir,
    }
}

fn answering(answer: &str) -> Option<Vec<String>> {
    Some(vec![format!("{}\n", js::stringify(&json!({ "answer": answer })))])
}

fn env_of(socket: &str) -> Env {
    [
        ("KSPROXY_ASK_SOCKET".to_owned(), socket.to_owned()),
        ("KSPROXY_ASK_TOKEN".to_owned(), a_token()),
    ]
    .into()
}

/// Runs the helper in this process: the exit code and what it wrote.
async fn in_process(argv: &[&str], env: &Env) -> Gave {
    let argv: Vec<String> = argv.iter().map(|word| (*word).to_owned()).collect();
    let mut out = String::new();
    let code = main(&argv, env, |text| out.push_str(text)).soon().await;
    gave(code, &out)
}

/// Runs the helper as its own process, as the program file does.
async fn as_process(args: &[&str], more: &Env) -> Gave {
    let dir = Scratch::new();
    let program = helper_program(&dir, "ksproxy");
    let mut env = Env::from_process();
    env.extend(more.iter().map(|(name, value)| (name.clone(), value.clone())));
    env.insert("KSPROXY_PART".into(), "askpass".into());
    run(&program, args, &env, |_| {}).soon().await
}

#[tokio::test]
async fn helper_process() {
    world::helper_process().await;
}

#[test]
fn the_limits_of_the_helper() {
    assert_eq!((MAX_ASK_LINE_BYTES, MAX_ANSWER_BYTES), (4096, 1023));
    assert_eq!((MAX_REPLY_BYTES, ASK_TIME_LIMIT.as_millis()), (8192, 120_000));
}

#[test]
fn fits_one_line_answers_as_node() {
    answers::check("ssh-askpass", "fitsOneLine", |a| {
        // Only a text can be an answer here: the type rules the others out.
        Ok(a[0].as_str().is_some_and(fits_one_line).into())
    });
    assert!(fits_one_line(&"x".repeat(1023)) && !fits_one_line(&"é".repeat(512)));
}

#[tokio::test]
async fn without_an_argument_it_ends_at_once() {
    assert_eq!(in_process(&[], &Env::new()).await, gave(0, ""));
    assert_eq!(as_process(&[], &Env::new()).await, gave(0, ""));
}

#[tokio::test]
async fn it_sends_one_line_and_prints_the_answer() {
    let s = server(answering("s3cret"));
    let env = env_of(&s.socket);
    assert_eq!(in_process(&["4242", QUESTION], &env).await, gave(0, "s3cret\n"));
    assert_eq!(as_process(&["4243", QUESTION], &env).await, gave(0, "s3cret\n"));
    let line = |pid: i32| json!({ "token": a_token(), "pid": pid, "prompt": QUESTION });
    assert_eq!(*s.lines.lock().expect("the lines"), [line(4242), line(4243)]);
}

#[tokio::test]
async fn an_empty_answer_is_an_empty_line() {
    let s = server(answering(""));
    let got = in_process(&["4242", "Verification code: "], &env_of(&s.socket)).await;
    assert_eq!(got, gave(0, "\n"));
}

#[tokio::test]
async fn an_answer_in_pieces_is_read_up_to_its_line_end() {
    let s = server(Some(vec!["{\"ans".into(), "wer\":\"s3cret\"}\nmore".into()]));
    assert_eq!(
        in_process(&["4242", QUESTION], &env_of(&s.socket)).await,
        gave(0, "s3cret\n")
    );
}

#[tokio::test]
async fn a_long_question_is_sent_without_its_text() {
    let s = server(Some(Vec::new()));
    let long = "x".repeat(MAX_ASK_LINE_BYTES);
    assert_eq!(in_process(&["4242", &long], &env_of(&s.socket)).await, gave(1, ""));
    // The longest line that still has its text.
    let empty = js::stringify(&json!({ "token": a_token(), "pid": 4242, "prompt": "" }));
    let fits = "x".repeat(MAX_ASK_LINE_BYTES - 1 - empty.len());
    for prompt in [fits.clone(), format!("{fits}x")] {
        in_process(&["4242", &prompt], &env_of(&s.socket)).await;
    }
    let long = json!({ "token": a_token(), "pid": 4242, "long": true });
    let whole = json!({ "token": a_token(), "pid": 4242, "prompt": fits });
    assert_eq!(*s.lines.lock().expect("the lines"), [long.clone(), whole, long]);
}

#[tokio::test]
async fn broken_arguments_and_variables_send_nothing() {
    let s = server(answering("s3cret"));
    let env = env_of(&s.socket);
    let with = |name: &str, value: Option<&str>| {
        let mut env = env.clone();
        env.remove(name);
        env.extend(value.map(|value| (name.to_owned(), value.to_owned())));
        env
    };
    let ask = ["4242", QUESTION];
    for (argv, env) in [
        (&["4242"][..], env.clone()),
        (&["4242", QUESTION, "more"], env.clone()),
        (&["nope", QUESTION], env.clone()),
        (&["0", QUESTION], env.clone()),
        (&["", QUESTION], env.clone()),
        (&["-3", QUESTION], env.clone()),
        (&["1.5", QUESTION], env.clone()),
        (&ask, with("KSPROXY_ASK_SOCKET", None)),
        (&ask, with("KSPROXY_ASK_TOKEN", None)),
        (&ask, with("KSPROXY_ASK_SOCKET", Some(""))),
        (&ask, with("KSPROXY_ASK_TOKEN", Some(""))),
    ] {
        assert_eq!(in_process(argv, &env).await, gave(1, ""), "{argv:?}");
    }
    assert!(s.lines.lock().expect("the lines").is_empty());
}

#[tokio::test]
async fn a_socket_that_gives_no_answer_or_a_broken_one_gives_nothing() {
    let dir = Scratch::new();
    let missing = env_of(&dir.at("none"));
    assert_eq!(in_process(&["4242", QUESTION], &missing).await, gave(1, ""));
    assert_eq!(as_process(&["4242", QUESTION], &missing).await, gave(1, ""));
    for reply in [
        String::new(),
        "{\"answer\":\"s3cret\"}".into(),
        "not json\n".into(),
        "null\n".into(),
        "[\"s3cret\"]\n".into(),
        "{\"answer\":42}\n".into(),
        "{\"answers\":\"s3cret\"}\n".into(),
        "{\"answer\":\"s3cret\",\"more\":1}\n".into(),
        "{\"answer\":\"two\\nlines\"}\n".into(),
        format!("{{\"answer\":\"{}\"}}\n", "x".repeat(MAX_ANSWER_BYTES + 1)),
        "x".repeat(MAX_REPLY_BYTES + 1),
        format!("{{\"answer\":\"{}\"}}\n", "x".repeat(MAX_REPLY_BYTES)),
    ] {
        let s = server(Some(vec![reply.clone()]));
        let got = in_process(&["4242", QUESTION], &env_of(&s.socket)).await;
        assert_eq!(got, gave(1, ""), "{reply}");
    }
}

#[tokio::test]
async fn ask_once_gives_up_after_its_time_limit() {
    let s = server(None);
    let began = Instant::now();
    let ask = |ms| {
        let limit = Duration::from_millis(ms);
        let token = a_token();
        let socket = s.socket.clone();
        async move { ask_once(&socket, &token, 4242.0, QUESTION, limit).soon().await }
    };
    assert_eq!(ask(100).soon().await, None);
    assert!(began.elapsed() < Duration::from_secs(5));
    assert_eq!(s.lines.lock().expect("the lines").len(), 1);
    let s = server(answering("s3cret"));
    let answer = ask_once(&s.socket, &a_token(), 4242.0, QUESTION, Duration::from_secs(5))
        .soon()
        .await;
    assert_eq!(answer.as_deref(), Some("s3cret"));
}
