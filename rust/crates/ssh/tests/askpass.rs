//! src/kinds/ssh/askpass.js: the recorded answers, the cases of test/ssh-askpass-server.test.js and random questions.

use ksp_base::login_texts::{CANNOT_SHOW, HELPER_NO_ANSWER, NO_TERMINAL, NOT_ANSWERED, RECONNECT_CANNOT};
use ksp_base::opening_line::Exclusive;
use ksp_base::stand_ins::StandInTerminal;
use ksp_base::traits::{AskLogin, Boxed, OwnerTerminal, Stop, Turn, Typed};
use ksp_base::{Env, answers, exec, js, paths};
use ksp_ssh::askpass::{
    ASK_PROGRAM_NAME, Answered, AskpassServer, Decision, MAX_ASK_CONNECTIONS, Question, Questions, ServerOptions,
    TerminalQuestions, decide, is_password_question, program_text, question_text, shell_quote, ssh_password_problem,
};
use ksp_ssh::ssh_askpass::MAX_ASK_LINE_BYTES;
use serde_json::{Value, json};
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::FileTypeExt;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::sync::{oneshot, watch};
use tokio::time::sleep;

mod common;
#[path = "common/world.rs"]
mod world;
use common::{lines, none_differ, random_files, text};
use world::{
    Gave, NAME, Scratch, Soon, VALUE, World, always, gave, helper_program, mode, names, other, output, raw, read,
    result, run, socket, token, until, why,
};

const Q_PASSWORD: &str = "alice@web1's password: ";
const Q_KBDINT: &str = "(alice@web1) Password: ";
const Q_JUMP: &str = "alice@jump1's password: ";
const Q_HOST_KEY: &str = "The authenticity of host '[web1]:2222 ([192.0.2.10]:2222)' can't be established.\nED25519 key fingerprint is SHA256:Xq0bWm2l1mR6c9tYkq6S2yH9b9nq3n0m0zj8qv7m1aQ.\nThis key is not known by any other names.\nAre you sure you want to continue connecting (yes/no/[fingerprint])? ";

/// The stand-in of a process: a script of /bin/sh under a name of our own. ps shows its path in the arguments of its
/// process, and the script of -c runs in that same process, so it is the parent of what it starts.
const STAND_IN: &str = "#!/bin/sh\n[ \"$1\" = -c ] || exit 2\nshift\neval \"$1\"\n";
/// Asks the helper as ssh does: the program in PROG, the question in Q, the answer into the file OUT.
const ASKS: &str = "\"$PROG\" \"$Q\" > \"$OUT\"; echo \"after $?\"";
const KILLED: Gave = Gave {
    code: None,
    signal: Some(libc::SIGKILL),
    out: String::new(),
};

#[tokio::test]
async fn helper_process() {
    world::helper_process().await;
}

fn line(message: Value) -> String {
    format!("{}\n", js::stringify(&message))
}

fn asks(login: &dyn AskLogin, pid: u32, prompt: &str) -> String {
    line(json!({ "token": token(login), "pid": pid, "prompt": prompt }))
}

fn answer_line(answer: &str) -> String {
    line(json!({ "answer": answer }))
}

impl World {
    fn stand_in(&self, name: &str) -> String {
        self.root.script(name, STAND_IN)
    }

    fn out(&self) -> String {
        self.root.at("answer")
    }

    /// The environment of a stand-in that asks.
    fn asking(&self, login: &dyn AskLogin, question: &str) -> Env {
        let mut env = login.env().clone();
        let program = env["SSH_ASKPASS"].clone();
        for (name, value) in [("PROG", program), ("Q", question.into()), ("OUT", self.out())] {
            env.insert(name.into(), value);
        }
        env
    }
}

fn is_aborted(stop: &Stop) -> bool {
    *stop.borrow()
}

#[test]
fn the_functions_answer_as_node() {
    answers::check("kinds.ssh.askpass", "decide", |a| {
        let pid = a[0]["pid"].as_u64().ok_or("no pid")?;
        let started = a[0]["startedPid"].as_u64().and_then(|pid| u32::try_from(pid).ok());
        Ok(
            match decide(pid, started, text(&a[0]["prompt"]), a[0]["asked"] == true) {
                Decision::Password => "password",
                Decision::Refused => "refused",
                Decision::Other => "other",
            }
            .into(),
        )
    });
    answers::check("kinds.ssh.askpass", "questionText", |a| {
        let jump = a.get(2).is_some_and(|how| how["jump"] == true);
        Ok(question_text(text(&a[0]), text(&a[1]), jump).into())
    });
    answers::check("kinds.ssh.askpass", "sshPasswordProblem", |a| {
        Ok(json!(ssh_password_problem(text(&a[0]), text(&a[1]))))
    });
    answers::check("kinds.ssh.askpass", "shellQuote", |a| {
        Ok(shell_quote(text(&a[0])).into())
    });
    answers::check("kinds.ssh.askpass", "programText", |a| {
        let own = program_text(text(&a[0]));
        let Some(helper) = a[1].as_str() else {
            return Ok(own.into());
        };
        // Node with a script file beside it: ksproxy in Rust is always one program file.
        let quoted = shell_quote(text(&a[0]));
        let call = format!("{quoted} --disable-sigusr1 {}", shell_quote(helper));
        let own = own.replace(
            &format!("{{ KSPROXY_PART=askpass {quoted}; exit; }}"),
            &format!("exec {call}"),
        );
        Ok(own.replace(&format!("KSPROXY_PART=askpass {quoted}"), &call).into())
    });
}

#[test]
fn a_password_question_of_openssh_is_one_and_nothing_else() {
    assert_eq!((ASK_PROGRAM_NAME, MAX_ASK_CONNECTIONS), ("ssh-askpass", 8));
    for text in [
        Q_PASSWORD,
        Q_KBDINT,
        "Password: ",
        Q_JUMP,
        "Password:",
        "password: ",
        "Password for alice@web1:",
        "PASSWORD: ",
    ] {
        assert!(is_password_question(text), "{text}");
    }
    for text in [
        "Enter password:",
        "LDAP Password:",
        "Old password: ",
        "New password: ",
        "One-time password (OATH) for alice@web1: ",
        "Enter passphrase for key /home/alice/.ssh/id_ed25519: ",
        "Enter PIN for ED25519-SK key: ",
        "Verification code: ",
        "Passwort: ",
        Q_HOST_KEY,
        "Password: \n",
        " Password: ",
        "(a b@web1) Password: ",
        "alice@web1's password:  ",
    ] {
        assert!(!is_password_question(text), "{text}");
    }
}

#[test]
fn random_questions_answer_as_node() {
    let (mut count, mut passwords, mut wrong) = (0, 0, Vec::new());
    for case in random_files("questions").iter().flat_map(|file| lines(file)) {
        count += 1;
        let prompt = text(&case["prompt"]);
        let got = (
            is_password_question(prompt),
            question_text(text(&case["target"]), prompt, case["jump"] == true),
        );
        passwords += usize::from(got.0);
        if json!(got.0) != case["password"] || got.1 != text(&case["shown"]) {
            wrong.push(format!("{}\n  Rust: {got:?}", js::stringify(&case)));
        }
    }
    none_differ(count, &wrong);
    assert!(count > 1000 && passwords > 100, "{count}, {passwords}");
}

#[tokio::test]
async fn the_socket_and_the_program_are_private_and_close_removes_both() {
    let w = World::new();
    let (socket, program) = (w.server.socket().to_owned(), w.server.program().to_owned());
    assert_eq!(socket, paths::ask_socket_path(&w.env).expect("a path"));
    assert_eq!(program, format!("{}/ssh-askpass", w.session));
    assert!(fs::metadata(&socket).expect("the socket").file_type().is_socket());
    assert_eq!((mode(&socket), mode(&program)), (0o600, 0o700));
    assert_eq!(read(&program), program_text(&w.root.at("ksproxy")));
    assert_eq!(names(&w.session), ["ssh-askpass"]);
    w.server.close().soon().await;
    assert!(fs::metadata(&socket).is_err() && fs::metadata(&program).is_err());
    w.server.close().soon().await;
    let refused = w.server.login("web1", NAME, VALUE, None).err();
    assert_eq!(refused.as_deref(), Some("the ssh helper is closed"));
}

#[tokio::test]
async fn the_helper_is_this_program_when_no_other_is_named() {
    let root = Scratch::new();
    let env: Env = [("KSPROXY_STATE_DIR".to_owned(), root.path.clone())].into();
    let folder = paths::socket_dir(&env).expect("a path");
    fs::create_dir_all(folder).expect("the socket folder");
    let old = paths::ask_socket_path(&env).expect("a path");
    fs::write(&old, "old").expect("an old file");
    let server = AskpassServer::open(ServerOptions::new(&env, &root.path)).expect("the helper");
    assert!(fs::metadata(&old).expect("the socket").file_type().is_socket());
    let own = std::env::current_exe().expect("this program");
    assert_eq!(read(server.program()), program_text(own.to_str().expect("UTF-8")));
    server.close().soon().await;
}

#[tokio::test]
async fn it_fails_cleanly_without_its_folders() {
    let root = Scratch::new();
    let env: Env = [("KSPROXY_STATE_DIR".to_owned(), root.path.clone())].into();
    let open = |session: &str| {
        AskpassServer::open(ServerOptions::new(&env, session))
            .err()
            .expect("an error")
    };
    let socket = paths::ask_socket_path(&env).expect("a path");
    assert_eq!(open(&root.path), format!("listen EACCES: permission denied {socket}"));
    assert!(names(&root.path).is_empty());
    let folder = paths::socket_dir(&env).expect("a path");
    fs::write(&folder, "").expect("a file");
    assert_eq!(open(&root.path), format!("listen ENOTDIR: not a directory {socket}"));
    fs::remove_file(&folder).expect("the file");
    fs::create_dir(&folder).expect("the socket folder");
    assert!(open(&root.at("none")).starts_with("ENOENT: no such file or directory, open '"));
    // The program file cannot take the place of a folder: the temporary file goes too.
    root.dir("taken/ssh-askpass/x");
    assert!(open(&root.at("taken")).starts_with("EISDIR"));
    assert_eq!(names(&root.at("taken")), ["ssh-askpass"]);
    assert!(names(&folder).is_empty());
}

#[tokio::test]
async fn a_login_has_an_environment_of_its_own_without_the_value() {
    let w = World::with(&[("SSH_ASKPASS_PROMPT", "none"), ("KEEP_ME", "yes")], 5000);
    let (one, two) = (w.login(None), w.login(None));
    let env = one.env();
    assert_eq!(env["SSH_ASKPASS"], w.server.program());
    assert_eq!(env["SSH_ASKPASS_REQUIRE"], "force");
    assert_eq!(env["KSPROXY_ASK_SOCKET"], w.server.socket());
    assert!(token(&*one).len() == 64 && token(&*one).chars().all(|c| "0123456789abcdef".contains(c)));
    assert_ne!(token(&*one), token(&*two));
    assert_eq!(env["KEEP_ME"], "yes");
    assert!(!env.contains_key("SSH_ASKPASS_PROMPT") && w.env.contains_key("SSH_ASKPASS_PROMPT"));
    assert!(env.values().all(|value| !value.contains(VALUE)));
    assert!(!is_aborted(&one.stop()));
    assert_eq!(result(&*one), (false, false, None));
    assert_eq!((one.name(), one.program()), (NAME, w.server.program()));
}

#[tokio::test]
async fn a_write_that_finds_no_reader_is_no_answer() {
    let w = World::new();
    for _ in 0..20 {
        let login = w.login(None);
        login.started(10);
        let mut stream = UnixStream::connect(socket(&*login)).soon().await.expect("the socket");
        // The question and at once the end of the client.
        stream
            .write_all(asks(&*login, 10, Q_PASSWORD).as_bytes())
            .soon()
            .await
            .expect("the line");
        drop(stream);
        let stop = login.stop();
        until("the question", || login.result().asked).await;
        until("the end", || is_aborted(&stop) || login.result().given).await;
        // The answer can have been handed over before the client went: both are true then.
        let want = if login.result().given {
            (true, true, None)
        } else {
            (true, false, why(HELPER_NO_ANSWER))
        };
        assert_eq!(result(&*login), want);
    }
}

#[tokio::test]
async fn a_value_that_ssh_cannot_take_makes_no_login() {
    let w = World::new();
    let refused = |value: &str| w.server.login("web1", NAME, value, None).err().expect("an error");
    assert_eq!(refused(""), "WEB1_PASSWORD is not set");
    assert_eq!(refused("a\nb"), ssh_password_problem(NAME, "a\nb").expect("a problem"));
}

#[tokio::test]
async fn the_password_question_gets_the_value_and_it_is_nowhere_else() {
    let w = World::new();
    let ssh = w.stand_in("ssh");
    let login = w.login(None);
    let record = w.root.at("record");
    let script = format!("echo \"$0 $*\" > '{record}'; env >> '{record}'; {ASKS}");
    let env = w.asking(&*login, Q_PASSWORD);
    let r = run(&ssh, &["-c", &script], &env, |pid| login.started(pid)).soon().await;
    assert_eq!(r, gave(0, "after 0\n"));
    assert_eq!(read(&w.out()), format!("{VALUE}\n"));
    assert_eq!(result(&*login), (true, true, None));
    let stop = login.stop();
    assert!(!is_aborted(&stop));
    fs::remove_file(w.out()).expect("the answer");
    let folders = [
        w.session.clone(),
        paths::socket_dir(&w.env).expect("a path"),
        w.root.path.clone(),
    ];
    for dir in folders {
        for name in names(&dir) {
            let file = format!("{dir}/{name}");
            if fs::metadata(&file).expect("a file").is_file() {
                assert!(!read(&file).contains(VALUE), "{file}");
            }
        }
    }
    login.end();
    assert!(is_aborted(&stop));
    assert_eq!(result(&*login), (true, true, None));
}

#[tokio::test]
async fn the_password_question_again_ends_the_login_and_its_ssh() {
    let w = World::new();
    let ssh = w.stand_in("ssh");
    let login = w.login(None);
    let mut env = w.asking(&*login, Q_KBDINT);
    env.insert("Q2".into(), Q_PASSWORD.into());
    let script = "\"$PROG\" \"$Q\" > \"$OUT\"; \"$PROG\" \"$Q2\" >> \"$OUT\"; echo \"after $?\"";
    let r = run(&ssh, &["-c", script], &env, |pid| login.started(pid)).soon().await;
    assert_eq!(r, KILLED);
    assert_eq!(read(&w.out()), format!("{VALUE}\n"));
    assert_eq!(result(&*login), (true, true, why("the server refused WEB1_PASSWORD")));
    assert!(is_aborted(&login.stop()));
}

#[tokio::test]
async fn the_question_of_a_jump_never_gets_the_value() {
    let w = World::new();
    let ssh = w.stand_in("ssh");
    let asked: Arc<Mutex<Vec<(String, bool)>>> = Arc::default();
    let kept = asked.clone();
    let login = w.login(other(move |text, jump, _| {
        kept.lock().expect("the questions").push((text, jump));
        async { Answered::Text("jump-secret".into()) }
    }));
    let mut env = w.asking(&*login, Q_JUMP);
    env.insert("INNER".into(), ssh.clone());
    let script = format!("\"$INNER\" -c '{ASKS}'; echo \"outer $?\"");
    let r = run(&ssh, &["-c", &script], &env, |pid| login.started(pid)).soon().await;
    assert_eq!(r, gave(0, "after 0\nouter 0\n"));
    assert_eq!(read(&w.out()), "jump-secret\n");
    assert_eq!(*asked.lock().expect("the questions"), [(Q_JUMP.to_owned(), true)]);
    assert_eq!(result(&*login), (false, false, None));
}

#[tokio::test]
async fn a_question_before_started_does_not_get_the_value() {
    let w = World::new();
    let ssh = w.stand_in("ssh");
    let login = w.login(None);
    let r = run(&ssh, &["-c", ASKS], &w.asking(&*login, Q_PASSWORD), |_| {})
        .soon()
        .await;
    assert_eq!(r, KILLED);
    assert_eq!(read(&w.out()), "");
    assert_eq!(result(&*login), (false, false, why(RECONNECT_CANNOT)));
}

#[tokio::test]
async fn another_question_gets_its_answer_but_never_an_empty_password() {
    let w = World::new();
    let login = w.login(other(|text, _, _| async move {
        Answered::Text(if text == Q_HOST_KEY { "yes" } else { "" }.into())
    }));
    login.started(10);
    let ask = |pid, prompt| raw(socket(&*login), asks(&*login, pid, prompt).leak());
    assert_eq!(ask(10, Q_HOST_KEY).soon().await, answer_line("yes"));
    assert_eq!(ask(10, "Verification code: ").soon().await, answer_line(""));
    assert_eq!(result(&*login), (false, false, None));
    assert_eq!(ask(11, Q_JUMP).soon().await, "");
    assert_eq!(result(&*login), (false, false, why(NOT_ANSWERED)));
    assert!(is_aborted(&login.stop()));
}

#[tokio::test]
async fn no_answer_or_a_broken_one_ends_the_login() {
    let w = World::new();
    let long: &'static str = "x".repeat(1024).leak();
    for other in [
        other(|_, _, _| async { Answered::Nothing }),
        always("two\nlines"),
        always(long),
    ] {
        let login = w.login(other);
        login.started(10);
        assert_eq!(raw(socket(&*login), &asks(&*login, 10, Q_HOST_KEY)).soon().await, "");
        assert_eq!(result(&*login), (false, false, why(NOT_ANSWERED)));
        assert!(is_aborted(&login.stop()));
    }
}

#[tokio::test]
async fn at_a_reconnect_another_question_ends_the_login_and_its_token() {
    let w = World::new();
    let login = w.login(None);
    login.started(10);
    assert_eq!(raw(socket(&*login), &asks(&*login, 10, Q_HOST_KEY)).soon().await, "");
    assert_eq!(result(&*login), (false, false, why(RECONNECT_CANNOT)));
    assert!(is_aborted(&login.stop()));
    assert_eq!(raw(socket(&*login), &asks(&*login, 10, Q_PASSWORD)).soon().await, "");
    assert_eq!(result(&*login), (false, false, why(RECONNECT_CANNOT)));
}

type Other = Option<Arc<dyn Questions>>;

/// Questions that wait for their stop; each stop is kept.
fn until_stopped(late: Option<&'static str>) -> (Other, Arc<Mutex<Vec<Stop>>>) {
    let stops: Arc<Mutex<Vec<Stop>>> = Arc::default();
    let kept = stops.clone();
    let asking = other(move |_, _, stop: Stop| {
        kept.lock().expect("the stops").push(stop.clone());
        async move {
            let mut stop = stop;
            stop.wait_for(|on| *on).soon().await.ok();
            late.map_or(Answered::Nothing, |late| Answered::Text(late.into()))
        }
    });
    (asking, stops)
}

#[tokio::test]
async fn a_question_stops_when_the_helper_goes_and_when_the_login_ends() {
    let w = World::new();
    let (asking, stops) = until_stopped(None);
    let asked = |count: usize| {
        let stops = stops.clone();
        async move { until("a question", || stops.lock().expect("the stops").len() == count).await }
    };
    let first = w.login(asking.clone());
    first.started(10);
    let mut stream = UnixStream::connect(socket(&*first)).soon().await.expect("the socket");
    stream
        .write_all(asks(&*first, 10, Q_HOST_KEY).as_bytes())
        .soon()
        .await
        .expect("the line");
    asked(1).soon().await;
    drop(stream);
    until("the end of the login", || first.result().error.is_some()).await;
    assert!(is_aborted(&stops.lock().expect("the stops")[0]));
    assert_eq!(result(&*first), (false, false, why(NOT_ANSWERED)));

    let second = w.login(asking);
    second.started(10);
    let (path, line) = (socket(&*second).to_owned(), asks(&*second, 10, Q_HOST_KEY));
    let got = tokio::spawn(async move { raw(&path, &line).soon().await });
    asked(2).soon().await;
    second.end();
    assert_eq!(got.soon().await.expect("the answer"), "");
    assert!(is_aborted(&stops.lock().expect("the stops")[1]));
    assert_eq!(result(&*second), (false, false, None));
}

type Release = Arc<Mutex<Option<oneshot::Sender<()>>>>;

/// Questions that wait for `release`.
fn held() -> (Other, Release) {
    let release = Release::default();
    let kept = release.clone();
    let asking = other(move |_, _, _| {
        let (send, receive) = oneshot::channel();
        *kept.lock().expect("the sender") = Some(send);
        async move {
            receive.soon().await.expect("the release");
            Answered::Text("yes".into())
        }
    });
    (asking, release)
}

#[tokio::test]
async fn an_answer_that_finds_no_helper_any_more_is_none() {
    let w = World::new();
    let (asking, release) = held();
    let login = w.login(asking);
    login.started(10);
    let mut stream = UnixStream::connect(socket(&*login)).soon().await.expect("the socket");
    stream
        .write_all(asks(&*login, 10, Q_HOST_KEY).as_bytes())
        .soon()
        .await
        .expect("the line");
    until("the question", || release.lock().expect("the sender").is_some()).await;
    drop(stream);
    sleep(Duration::from_millis(50)).await;
    release
        .lock()
        .expect("the sender")
        .take()
        .expect("a sender")
        .send(())
        .expect("the question");
    until("the end of the login", || login.result().error.is_some()).await;
    assert_eq!(result(&*login), (false, false, why(HELPER_NO_ANSWER)));
}

#[tokio::test]
async fn a_token_is_good_for_its_own_login_only() {
    let w = World::new();
    let one = w.login(None);
    let two = w
        .server
        .login("web2", "WEB2_PASSWORD", "other value", None)
        .expect("a login");
    one.started(10);
    two.started(20);
    let path = socket(&*one);
    for token in [json!("f".repeat(64)), json!(42)] {
        let ask = line(json!({ "token": token, "pid": 10, "prompt": Q_PASSWORD }));
        assert_eq!(raw(path, &ask).soon().await, "");
    }
    let (a, b) = (asks(&*one, 10, Q_PASSWORD), asks(&*two, 20, Q_PASSWORD));
    let (a, b) = tokio::join!(raw(path, &a).soon(), raw(path, &b).soon());
    assert_eq!((a, b), (answer_line(VALUE), answer_line("other value")));
    // The token of one login is no proof for the pid of another.
    let three = w.login(None);
    three.started(30);
    assert_eq!(raw(path, &asks(&*three, 10, Q_PASSWORD)).soon().await, "");
    assert_eq!(three.result().error, why(RECONNECT_CANNOT));
    one.end();
    one.end();
    assert_eq!(raw(path, &asks(&*one, 10, Q_PASSWORD)).soon().await, "");
    assert_eq!((result(&*one), result(&*two)), ((true, true, None), (true, true, None)));
}

#[tokio::test]
async fn a_line_that_cannot_be_read_touches_no_login() {
    let w = World::with(&[], 200);
    let login = w.login(None);
    login.started(10);
    let whole = asks(&*login, 10, Q_PASSWORD);
    for text in [
        "x".repeat(MAX_ASK_LINE_BYTES + 1),
        asks(&*login, 10, &"y".repeat(MAX_ASK_LINE_BYTES)),
        whole.trim_end_matches('\n').into(),
        String::new(),
        "not json\n".into(),
        "null\n".into(),
        "[1]\n".into(),
        "\"text\"\n".into(),
    ] {
        assert_eq!(raw(socket(&*login), &text).soon().await, "", "{text}");
    }
    assert_eq!(result(&*login), (false, false, None));
    assert_eq!(raw(socket(&*login), &whole).soon().await, answer_line(VALUE));
}

#[tokio::test]
async fn a_client_that_keeps_its_side_open_is_dropped_after_the_limit() {
    let w = World::with(&[], 300);
    let login = w.login(None);
    login.started(10);
    let mut stream = UnixStream::connect(socket(&*login)).soon().await.expect("the socket");
    stream
        .write_all(asks(&*login, 10, Q_PASSWORD).as_bytes())
        .soon()
        .await
        .expect("the line");
    let mut got = String::new();
    stream.read_to_string(&mut got).soon().await.expect("the answer");
    assert_eq!(got, answer_line(VALUE));
    // Still open on the side of the server.
    stream.write_all(b"x").soon().await.expect("a reader");
    sleep(Duration::from_millis(600)).await;
    let late = stream.write_all(b"x").soon().await.expect_err("no reader");
    assert_eq!(late.kind(), ErrorKind::BrokenPipe);
}

#[tokio::test]
async fn a_question_that_cannot_be_shown_ends_its_login() {
    let w = World::new();
    for shape in [
        json!({ "pid": 10, "long": true }),
        json!({ "pid": 10 }),
        json!({ "pid": 10, "prompt": 42 }),
        json!({ "pid": "10", "prompt": Q_PASSWORD }),
        json!({ "pid": 0, "prompt": Q_PASSWORD }),
        json!({ "pid": 10.5, "prompt": Q_PASSWORD }),
        json!({ "pid": 10, "prompt": Q_PASSWORD, "more": 1 }),
        json!({ "pid": 10, "long": "yes" }),
    ] {
        let login = w.login(always("yes"));
        login.started(10);
        let mut request = shape.clone();
        request["token"] = token(&*login).into();
        assert_eq!(raw(socket(&*login), &line(request)).soon().await, "", "{shape}");
        assert_eq!(result(&*login), (false, false, why(CANNOT_SHOW)), "{shape}");
        assert!(is_aborted(&login.stop()) && !login.question_open());
    }
}

#[tokio::test]
async fn the_helper_sends_a_long_question_as_long() {
    let w = World::new();
    let ssh = w.stand_in("ssh");
    let login = w.login(always("yes"));
    let env = w.asking(&*login, &"z".repeat(5000));
    let r = run(&ssh, &["-c", ASKS], &env, |pid| login.started(pid)).soon().await;
    assert_eq!((r, read(&w.out())), (KILLED, String::new()));
    assert_eq!(result(&*login), (false, false, why(CANNOT_SHOW)));
}

#[tokio::test]
async fn at_most_eight_connections_are_open_at_once() {
    let w = World::with(&[], 60_000);
    let login = w.login(None);
    login.started(10);
    let mut idle = Vec::new();
    for _ in 0..MAX_ASK_CONNECTIONS {
        idle.push(UnixStream::connect(socket(&*login)).soon().await.expect("the socket"));
    }
    let request = asks(&*login, 10, Q_PASSWORD);
    assert_eq!(raw(socket(&*login), &request).soon().await, "");
    assert_eq!(result(&*login), (false, false, None));
    idle.pop();
    sleep(Duration::from_millis(100)).await;
    assert_eq!(raw(socket(&*login), &request).soon().await, answer_line(VALUE));
    // The close does not wait for the clients.
    tokio::time::timeout(Duration::from_secs(5), w.server.close())
        .await
        .expect("the close");
}

#[tokio::test]
async fn close_ends_every_login_its_questions_and_its_connections() {
    let w = World::new();
    let (asking, stops) = until_stopped(Some("late"));
    let login = w.login(asking);
    login.started(10);
    let (path, line) = (socket(&*login).to_owned(), asks(&*login, 10, Q_HOST_KEY));
    let got = tokio::spawn(async move { raw(&path, &line).soon().await });
    until("the question", || !stops.lock().expect("the stops").is_empty()).await;
    w.server.close().soon().await;
    assert!(is_aborted(&login.stop()));
    assert_eq!(got.soon().await.expect("the answer"), "");
    assert!(is_aborted(&stops.lock().expect("the stops")[0]));
    assert_eq!(result(&*login), (false, false, None));
}

#[tokio::test]
async fn without_an_answer_the_asking_ssh_is_ended_and_no_other() {
    let w = World::new();
    let (ssh, asker) = (w.stand_in("ssh"), w.stand_in("asker"));
    let login = w.login(None);
    let base = w.asking(&*login, Q_PASSWORD);
    let closed = w.root.at("closed-sock");
    let listener = tokio::net::UnixListener::bind(&closed).expect("a socket");
    tokio::spawn(async move { while listener.accept().soon().await.is_ok() {} });
    for (name, value) in [
        ("KSPROXY_ASK_SOCKET", w.root.at("none")),
        ("KSPROXY_ASK_SOCKET", closed),
        ("KSPROXY_ASK_TOKEN", "f".repeat(64)),
    ] {
        let mut env = base.clone();
        env.insert(name.into(), value);
        assert_eq!(run(&ssh, &["-c", ASKS], &env, |_| {}).soon().await, KILLED);
        assert_eq!(read(&w.out()), "");
        // As the child of another process, as the ssh of a jump: only the asking one is ended.
        env.insert("INNER".into(), ssh.clone());
        let script = format!("\"$INNER\" -c '{ASKS}'; echo \"outer $?\"");
        assert_eq!(
            run(&asker, &["-c", &script], &env, |_| {}).soon().await,
            gave(0, "outer 137\n")
        );
        // A process of another name is left alone: the helper only fails.
        assert_eq!(
            run(&asker, &["-c", ASKS], &env, |_| {}).soon().await,
            gave(0, "after 1\n")
        );
    }
    assert_eq!(result(&*login), (false, false, None));
}

#[tokio::test]
async fn the_trial_fails_without_its_program_and_leaves_its_caller_alive() {
    let root = Scratch::new();
    let gone = root.at("gone/ksproxy");
    let w = World::on(root, &[], 5000, &gone);
    let ssh = w.stand_in("ssh");
    let login = w.login(None);
    let env = w.asking(&*login, Q_PASSWORD);
    assert_eq!(
        run(login.program(), &[], login.env(), |_| {}).soon().await,
        gave(127, "")
    );
    assert_eq!(
        run(&ssh, &["-c", "\"$PROG\"; echo \"alive $?\""], &env, |_| {})
            .soon()
            .await,
        gave(0, "alive 127\n")
    );
    // With a question the asking ssh is ended all the same.
    assert_eq!(run(&ssh, &["-c", ASKS], &env, |_| {}).soon().await, KILLED);
    assert_eq!(read(&w.out()), "");
    // A notice of ssh ends quietly and asks nothing.
    let mut notice = env.clone();
    notice.insert("SSH_ASKPASS_PROMPT".into(), "none".into());
    assert_eq!(
        run(&ssh, &["-c", ASKS], &notice, |_| {}).soon().await,
        gave(0, "after 0\n")
    );
    assert_eq!(read(&w.out()), "");
}

#[tokio::test]
async fn the_trial_ends_with_0_and_asks_nothing() {
    let w = World::new();
    let login = w.login(None);
    assert_eq!(run(login.program(), &[], login.env(), |_| {}).soon().await, gave(0, ""));
    assert_eq!(result(&*login), (false, false, None));
}

#[tokio::test]
async fn a_program_whose_path_has_a_space_and_a_quote_works() {
    let root = Scratch::new();
    root.dir("it's a dir");
    let own = helper_program(&root, "it's a dir/my ksproxy");
    let w = World::on(root, &[], 5000, &own);
    let ssh = w.stand_in("ssh");
    let login = w.login(None);
    let env = w.asking(&*login, Q_PASSWORD);
    assert_eq!(run(login.program(), &[], login.env(), |_| {}).soon().await, gave(0, ""));
    let r = run(&ssh, &["-c", ASKS], &env, |pid| login.started(pid)).soon().await;
    assert_eq!((r, read(&w.out())), (gave(0, "after 0\n"), format!("{VALUE}\n")));
}

#[tokio::test]
async fn the_program_file_gives_the_part_the_words_and_the_exit_code() {
    let root = Scratch::new();
    let program = root.script(
        "it's ksproxy",
        "#!/bin/sh\nprintf \"%s|\" \"$KSPROXY_PART\" \"$#\" \"$@\"\nexit ${STUB_CODE:-0}\n",
    );
    let file = root.script("ssh-askpass", &program_text(&program));
    let mut env = Env::from_process();
    assert_eq!(run(&file, &[], &env, |_| {}).soon().await, gave(0, "askpass|0|"));
    let asked = run(&file, &["root@web1's password: "], &env, |_| {}).soon().await;
    let own = std::process::id();
    assert_eq!(asked, gave(0, &format!("askpass|2|{own}|root@web1's password: |")));
    env.insert("STUB_CODE".into(), "3".into());
    assert_eq!(run(&file, &[], &env, |_| {}).soon().await.code, Some(3));
}

/// A terminal that is none: it can ask nothing.
struct NoTerminal(StandInTerminal);

impl Exclusive for NoTerminal {
    fn run<'a>(&'a self, work: Box<dyn FnOnce(bool) + Send + 'a>) -> Boxed<'a, ()> {
        self.0.run(work)
    }
}

impl OwnerTerminal for NoTerminal {
    fn can_ask(&self) -> bool {
        false
    }
    fn exclusive(&self, _: bool) -> Boxed<'_, Box<dyn Turn + '_>> {
        panic!("asked")
    }
    fn note(&self, _: &str) {}
    fn ctrl_c_cancels<'a>(
        &'a self,
        _: Option<Stop>,
        _: Option<Arc<dyn Fn() + Send + Sync>>,
        work: Boxed<'a, ()>,
    ) -> Boxed<'a, ()> {
        work
    }
    fn stop(&self) {}
    fn stopped(&self) -> bool {
        false
    }
}

#[tokio::test]
async fn a_question_in_the_terminal_gives_what_was_typed() {
    let terminal = Arc::new(StandInTerminal::new([
        Typed::Text("yes".into()),
        Typed::Text("jump-secret".into()),
        Typed::Cancelled,
        Typed::TooLong,
        Typed::Text(String::new()),
    ]));
    let questions = TerminalQuestions(Some(terminal.clone()));
    let ask = |text: &'static str, jump| {
        let (_send, stop) = watch::channel(false);
        questions.ask(Question {
            text,
            target: "web1",
            jump,
            stop,
        })
    };
    assert!(matches!(ask(Q_HOST_KEY, false).soon().await, Answered::Text(text) if text == "yes"));
    assert!(matches!(ask(Q_JUMP, true).soon().await, Answered::Text(text) if text == "jump-secret"));
    assert!(matches!(ask(Q_JUMP, true).soon().await, Answered::Nothing));
    assert!(matches!(ask(Q_JUMP, true).soon().await, Answered::Nothing));
    assert!(matches!(ask(Q_HOST_KEY, false).soon().await, Answered::Text(text) if text.is_empty()));
    let shown = terminal.said();
    assert_eq!(shown[0], question_text("web1", Q_HOST_KEY, false));
    assert_eq!(shown[1], question_text("web1", Q_JUMP, true));
    let none = TerminalQuestions(Some(Arc::new(NoTerminal(StandInTerminal::default()))));
    let question = Question {
        text: Q_JUMP,
        target: "web1",
        jump: true,
        stop: watch::channel(false).1,
    };
    assert!(matches!(none.ask(question).soon().await, Answered::Failed(why) if why == NO_TERMINAL));
}

#[tokio::test]
async fn a_login_with_the_terminal() {
    let w = World::new();
    let terminal = Arc::new(StandInTerminal::new([
        Typed::Text("yes".into()),
        Typed::Text(String::new()),
    ]));
    let login = w.login(Some(Arc::new(TerminalQuestions(Some(terminal.clone())))));
    login.started(10);
    let ask = |pid, prompt| raw(socket(&*login), asks(&*login, pid, prompt).leak());
    assert_eq!(ask(10, Q_HOST_KEY).soon().await, answer_line("yes"));
    assert_eq!(ask(10, Q_PASSWORD).soon().await, answer_line(VALUE));
    assert_eq!(ask(11, Q_JUMP).soon().await, "");
    assert_eq!(result(&*login), (true, true, why(NOT_ANSWERED)));
    assert!(terminal.said().iter().all(|line| !line.contains(VALUE)));

    let none = w.login(Some(Arc::new(TerminalQuestions(None))));
    none.started(10);
    assert_eq!(raw(socket(&*none), &asks(&*none, 10, Q_HOST_KEY)).soon().await, "");
    assert_eq!(result(&*none), (false, false, why(NO_TERMINAL)));
    assert!(is_aborted(&none.stop()));
}

#[tokio::test]
async fn a_question_of_another_pid_or_before_started_is_one_of_a_jump() {
    let w = World::new();
    let seen: Arc<Mutex<Vec<bool>>> = Arc::default();
    let kept = seen.clone();
    let login = w.login(other(move |_, jump, _| {
        kept.lock().expect("the questions").push(jump);
        async { Answered::Text("yes".into()) }
    }));
    let ask = |pid| raw(socket(&*login), asks(&*login, pid, Q_HOST_KEY).leak());
    assert_eq!(ask(10).soon().await, answer_line("yes"));
    login.started(10);
    assert_eq!(ask(10).soon().await, answer_line("yes"));
    assert_eq!(ask(11).soon().await, answer_line("yes"));
    assert_eq!(*seen.lock().expect("the questions"), [true, false, true]);
}

#[tokio::test]
async fn a_question_is_open_while_it_waits() {
    let w = World::new();
    let (asking, release) = held();
    let login = w.login(asking);
    login.started(10);
    assert!(!login.question_open());
    let (path, line) = (socket(&*login).to_owned(), asks(&*login, 10, Q_HOST_KEY));
    let got = tokio::spawn(async move { raw(&path, &line).soon().await });
    until("the question", || release.lock().expect("the sender").is_some()).await;
    assert!(login.question_open());
    release
        .lock()
        .expect("the sender")
        .take()
        .expect("a sender")
        .send(())
        .expect("the question");
    assert_eq!(got.soon().await.expect("the answer"), answer_line("yes"));
    assert!(!login.question_open());
}

/// A program that ends as soon as it has the answer: the login has to say then that it gave it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_that_was_read_is_always_given() {
    let w = World::new();
    for _ in 0..300 {
        let login = w.login(None);
        login.started(10);
        assert_eq!(
            raw(socket(&*login), &asks(&*login, 10, Q_PASSWORD)).soon().await,
            answer_line(VALUE)
        );
        assert!(login.result().given);
    }
}

#[test]
fn a_command_of_a_test_has_no_inherited_variable() {
    // `run` of these tests is built on `exec::command`, as the port is.
    let out = output(&mut exec::command("/usr/bin/env", &Env::new()));
    assert!(out.stdout.is_empty());
}

// ---- what is given up half way: Rust drops what Node always runs to its end ----

#[tokio::test]
async fn a_login_that_is_dropped_without_its_end_gives_the_value_to_nobody() {
    let w = World::new();
    let login = w.login(None);
    login.started(10);
    let (path, line, stop) = (socket(&*login).to_owned(), asks(&*login, 10, Q_PASSWORD), login.stop());
    drop(login);
    assert!(is_aborted(&stop));
    assert_eq!(raw(&path, &line).soon().await, "");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_login_that_ended_and_says_that_nothing_was_given_gives_nothing_later() {
    let w = World::new();
    let mut given = 0;
    for turn in 0..3000u64 {
        let login = w.login(None);
        login.started(10);
        let (path, line) = (socket(&*login).to_owned(), asks(&*login, 10, Q_PASSWORD));
        let asking = tokio::spawn(async move { raw(&path, &line).soon().await });
        // The end comes at any moment of the question.
        let result = tokio::task::spawn_blocking(move || {
            let begun = std::time::Instant::now();
            while begun.elapsed() < Duration::from_micros(turn % 300) {
                std::hint::spin_loop();
            }
            login.end();
            login.result()
        })
        .soon()
        .await
        .unwrap();
        let got = asking.soon().await.unwrap();
        assert!(
            result.given || got.is_empty(),
            "turn {turn}: it was handed over after the end"
        );
        assert_eq!(result.error, None);
        given += usize::from(result.given);
    }
    println!("{given} of 3000 got the value before the end");
}

#[tokio::test]
async fn a_helper_that_is_dropped_without_its_close_leaves_nothing() {
    let w = World::new();
    let login = w.login(None);
    let stop = login.stop();
    let World {
        root,
        env,
        session,
        server,
    } = w;
    let (path, program) = (server.socket().to_owned(), server.program().to_owned());
    drop(server);
    assert!(is_aborted(&stop));
    assert!(fs::metadata(&path).is_err() && fs::metadata(&program).is_err());

    // One that is closed leaves the files of the next one alone when it is dropped later; so does one whose close was
    // given up.
    let own = helper_program(&root, "ksproxy");
    let open = || {
        AskpassServer::open(ServerOptions {
            program: Some(&own),
            ..ServerOptions::new(&env, &session)
        })
        .unwrap()
    };
    let old = open();
    old.close().soon().await;
    let new = open();
    drop(old);
    assert!(fs::metadata(&path).is_ok() && fs::metadata(&program).is_ok());
    let kept = UnixStream::connect(&path).soon().await.unwrap();
    until("the connection", || true).await;
    let given_up = tokio::time::timeout(Duration::ZERO, new.close()).await;
    drop((kept, given_up));
    drop(new);
    assert!(fs::metadata(&path).is_err() && fs::metadata(&program).is_err());
    drop(root);
}

// A fault in the code that asks the owner ends its own login: the question is not open any more, and the ssh is told.
#[tokio::test]
async fn a_question_that_panics_ends_its_login_only() {
    let w = World::new();
    let faults: [Option<Arc<dyn Questions>>; 2] = [
        other(|_, _, _| async { panic!("a planted fault in a question") }),
        Some(Arc::new(Faulty)),
    ];
    for fault in faults {
        let login = w.login(fault);
        login.started(10);
        let asked = asks(&*login, 10, Q_HOST_KEY);
        assert_eq!(raw(socket(&*login), &asked).soon().await, "");
        assert!(!login.question_open());
        assert_eq!(result(&*login), (false, false, why(HELPER_NO_ANSWER)));
        assert!(is_aborted(&login.stop()));
    }
    let next = w.login(None);
    next.started(10);
    let asked = asks(&*next, 10, Q_PASSWORD);
    assert_eq!(raw(socket(&*next), &asked).soon().await, answer_line(VALUE));
    w.server.close().soon().await;
}

struct Faulty;

impl Questions for Faulty {
    fn ask<'a>(&'a self, _: Question<'a>) -> Boxed<'a, Answered> {
        panic!("a planted fault before a question")
    }
}

// test/ssh-askpass-server.test.js: the texts, letter for letter; the other tests compare with the constants.
#[test]
fn the_texts_of_a_login_that_ends_are_those_of_node() {
    for (text, node) in [
        (NOT_ANSWERED, "the question of ssh was not answered"),
        (CANNOT_SHOW, "ssh asked a question that ksproxy cannot show"),
        (HELPER_NO_ANSWER, "the ssh helper gave no answer"),
        (RECONNECT_CANNOT, "ssh asked a question that a reconnect cannot answer"),
        (NO_TERMINAL, "ssh asked a question, and ksproxy start has no terminal"),
    ] {
        assert_eq!(text, node);
    }
}

// "given only once the value was handed to the helper: a write that fails after it was queued is no answer". The
// client takes nothing from its end before it asks, so that the write of the value fails.
#[tokio::test]
async fn a_value_that_cannot_be_written_to_the_helper_was_not_given() {
    use std::io::Write;
    let w = World::new();
    for _ in 0..5 {
        let login = w.login(None);
        login.started(10);
        // The question and at once the end of the client, before the server, on this thread too, reads the line: its
        // write then finds no reader, on macOS as on Linux.
        let mut client = std::os::unix::net::UnixStream::connect(socket(&*login)).expect("the socket");
        client
            .write_all(asks(&*login, 10, Q_PASSWORD).as_bytes())
            .expect("the line");
        drop(client);
        let stop = login.stop();
        until("the end of the login", || is_aborted(&stop)).await;
        assert_eq!(result(&*login), (true, false, why(HELPER_NO_ANSWER)));
    }
}

/// A terminal whose question waits until its stop fires, and then is cancelled.
#[derive(Default)]
struct Waiting {
    inner: StandInTerminal,
    stopped: Arc<Mutex<Option<bool>>>,
}

struct WaitingTurn(Arc<Mutex<Option<bool>>>);

impl Turn for WaitingTurn {
    fn ask<'a>(&'a mut self, _: &'a str, stop: Option<Stop>) -> Boxed<'a, Typed> {
        Box::pin(async move {
            *self.0.lock().expect("the flag") = Some(false);
            let mut stop = stop.expect("the stop of the login");
            stop.wait_for(|on| *on).await.ok();
            *self.0.lock().expect("the flag") = Some(true);
            Typed::Cancelled
        })
    }

    fn note(&mut self, _: &str) {}

    fn ended(&self) -> bool {
        false
    }
}

impl Exclusive for Waiting {
    fn run<'a>(&'a self, work: Box<dyn FnOnce(bool) + Send + 'a>) -> Boxed<'a, ()> {
        self.inner.run(work)
    }
}

impl OwnerTerminal for Waiting {
    fn can_ask(&self) -> bool {
        true
    }
    fn exclusive(&self, _hidden: bool) -> Boxed<'_, Box<dyn Turn + '_>> {
        let flag = self.stopped.clone();
        Box::pin(async move { Box::new(WaitingTurn(flag)) as Box<dyn Turn + '_> })
    }
    fn note(&self, _: &str) {}
    fn ctrl_c_cancels<'a>(
        &'a self,
        _: Option<Stop>,
        _: Option<Arc<dyn Fn() + Send + Sync>>,
        work: Boxed<'a, ()>,
    ) -> Boxed<'a, ()> {
        work
    }
    fn stop(&self) {}
    fn stopped(&self) -> bool {
        false
    }
}

// "terminalQuestion: ... stopped ... is no answer": the end of the login reaches the question in the terminal.
#[tokio::test]
async fn the_end_of_a_login_stops_its_question_in_the_terminal() {
    let w = World::new();
    let terminal = Arc::new(Waiting::default());
    let flag = terminal.stopped.clone();
    let login = w.login(Some(Arc::new(TerminalQuestions(Some(terminal)))));
    login.started(10);
    let path = socket(&*login).to_owned();
    let line = asks(&*login, 10, Q_HOST_KEY);
    let asking = tokio::spawn(async move { raw(&path, &line).await });
    until("the question", || flag.lock().expect("the flag").is_some()).await;
    login.end();
    until("its stop", || *flag.lock().expect("the flag") == Some(true)).await;
    assert_eq!(asking.soon().await.expect("the helper"), "");
}
