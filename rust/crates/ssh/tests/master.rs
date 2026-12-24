//! src/kinds/ssh/master.js and password-login.js with a stand-in ssh: the cases of test/ssh.test.js, ssh-extra,
//! ssh-master-pid, ssh-master-askpass and the opens of identity-file.test.js. What needs `route_master_stderr`, which
//! is one for the process, is in tests/route.rs.

use ksp_base::login_texts::{HELPER_NO_ANSWER, NOT_ANSWERED, RECONNECT_CANNOT, after_it_got_text, refused_text};
use ksp_base::session::{command_line, pid_alive, signal};
use ksp_base::traits::{
    AskLogin, AskResult, Askpass, Master, MasterOpen, OpenFailed, PasswordLogin, SshConnections, Stop,
};
use ksp_base::{Env, Object, exec, js, paths, started};
use ksp_ssh::askpass::{Answered, MAX_ASK_CONNECTIONS};
use ksp_ssh::master::{
    CloseTimes, Login, Masters, OPEN_LIMIT, check_master, close_master, close_stale_sockets, master_args,
    no_question_env, open_master_within, stop_master,
};
use serde_json::json;
use std::fs;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::symlink;
use std::os::unix::process::ExitStatusExt;
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::net::UnixStream;
use tokio::sync::watch;
use tokio::time::sleep;

mod common;
#[path = "common/world.rs"]
mod world;
use common::object;
use world::{
    Fake, Helper, NAME, Scratch, Soon, VALUE, always, asked, env_of, helper_program, other, output, read, started,
    until, why, without_shell,
};

/// The process that stays as the shared connection, until it is killed.
const STAYS: &str = "while :; do sleep 0.05; done";

#[tokio::test]
async fn helper_process() {
    world::helper_process().await;
}

fn plain<'a>(socket: &'a str, host: &'a str) -> MasterOpen<'a> {
    MasterOpen {
        socket,
        host,
        extra: &[],
        identity_file: None,
        options: &[],
        stop: None,
        batch: false,
        login: None,
        hide: Arc::new(str::to_owned),
    }
}

async fn open(fake: &Fake, open: MasterOpen<'_>) -> Result<Option<i32>, String> {
    let opened = Masters.open_master(open, &fake.env).soon().await;
    opened.map(|master| master.pid).map_err(|failed| failed.error)
}

fn times(exit: u64, wait: u64, term: u64) -> CloseTimes {
    let [exit, wait, term] = [exit, wait, term].map(Duration::from_millis);
    CloseTimes { exit, wait, term }
}

fn way() -> Object {
    object(&json!({ "name": "web1", "host": "web1", "passwordEnv": NAME }))
}

/// One open with a saved password.
struct Saved<'a> {
    helper: &'a Helper,
    value: &'a str,
    reconnect: bool,
    limit: Duration,
    stop: Option<Stop>,
}

impl<'a> Saved<'a> {
    fn new(helper: &'a Helper) -> Self {
        Saved {
            helper,
            value: VALUE,
            reconnect: false,
            limit: OPEN_LIMIT,
            stop: None,
        }
    }

    async fn open(self, fake: &Fake, open: MasterOpen<'_>) -> Result<Master, OpenFailed> {
        let way = way();
        let open = MasterOpen {
            stop: self.stop,
            login: Some(PasswordLogin {
                askpass: self.helper,
                way: &way,
                value: self.value,
                reconnect: self.reconnect,
            }),
            ..open
        };
        open_master_within(open, self.limit, &fake.env).soon().await
    }

    async fn error(self, fake: &Fake) -> String {
        let socket = fake.socket.clone();
        self.open(fake, plain(&socket, "web1"))
            .soon()
            .await
            .expect_err("no connection")
            .error
    }
}

#[tokio::test]
async fn a_connection_opens_answers_and_closes() {
    let fake = Fake::new(&[]);
    let socket = &fake.socket;
    assert_eq!(open(&fake, plain(socket, "h")).soon().await, Ok(None));
    assert!(fs::metadata(socket).is_ok());
    assert!(Masters.check_master(socket, "h", &fake.env).soon().await);
    Masters.close_master(socket, "h", None, &fake.env).soon().await;
    assert!(fs::metadata(socket).is_err());
    assert!(!check_master(socket, "h", &fake.env).soon().await);
}

#[tokio::test]
async fn an_open_says_why_it_failed() {
    let mut fake = Fake::new(&[("FAIL", "bad")]);
    let socket = fake.socket.clone();
    assert_eq!(
        open(&fake, plain(&socket, "bad")).soon().await,
        Err("ssh exited with code 255".into())
    );
    assert!(fs::metadata(&socket).is_err());
    fake.set("NOSTAY", "1");
    assert_eq!(
        open(&fake, plain(&socket, "h")).soon().await,
        Err("the connection did not stay open".into())
    );
    let gone = fake.dir.at("no-such-ssh");
    fake.env.insert("KSPROXY_SSH".into(), gone.clone());
    assert_eq!(
        open(&fake, plain(&socket, "h")).soon().await,
        Err(format!("spawn {gone} ENOENT"))
    );
}

#[tokio::test]
async fn a_close_never_fails_and_removes_what_it_can() {
    let dir = Scratch::new();
    let env: Env = [("KSPROXY_SSH".to_owned(), dir.at("no-such-ssh"))].into();
    let socket = dir.at("sock");
    fs::write(&socket, "").expect("a file");
    close_master(&socket, "h", None, &env, CloseTimes::default())
        .soon()
        .await;
    assert!(fs::metadata(&socket).is_err());
    // A path that cannot be removed is left alone.
    dir.dir("sock/inner");
    close_master(&socket, "h", None, &env, CloseTimes::default())
        .soon()
        .await;
    assert!(fs::metadata(dir.at("sock/inner")).is_ok());
}

#[tokio::test]
async fn the_owners_words_go_to_the_ssh_that_opens_only() {
    let mut fake = Fake::new(&[]);
    fake.set("ENV", &fake.dir.at("env"));
    let key = fake.dir.at("shop key");
    fs::write(&key, "not a key\n").expect("a key");
    let options = ["Port=2222".to_owned(), "User=alice".to_owned()];
    let extra = ["-L".to_owned(), "127.0.0.1:8001:127.0.0.1:6443".to_owned()];
    let socket = fake.socket.clone();
    for (batch, identity_file) in [
        (false, None),
        (true, None),
        (false, Some(key.as_str())),
        (true, Some(&key)),
    ] {
        fs::remove_file(fake.dir.at("log")).ok();
        let words = MasterOpen {
            extra: &extra,
            identity_file,
            options: &options,
            batch,
            ..plain(&socket, "web1")
        };
        assert_eq!(open(&fake, words).soon().await, Ok(None));
        let login = Login {
            identity_file,
            options: &options,
            batch,
            password: false,
        };
        let control = |op: &str| ["-S", &socket, "-O", op, "web1"].map(str::to_owned).to_vec();
        let master = master_args(&socket, "web1", &extra, login);
        assert_eq!(fake.calls(), [control("exit"), master, control("check")]);
        let env = if batch {
            no_question_env(&fake.env)
        } else {
            fake.env.clone()
        };
        assert!(env_of(&fake.dir.at("env")) == without_shell(&env));
    }
}

#[tokio::test]
async fn a_key_file_that_is_none_starts_nothing() {
    let fake = Fake::new(&[]);
    let socket = &fake.socket;
    let with = |file: String| {
        let fake = &fake;
        async move {
            let dir = fake.dir.path.clone();
            let hide = move |text: &str| text.replace(&dir, "[dir]");
            let words = MasterOpen {
                identity_file: Some(&file),
                hide: Arc::new(hide),
                ..plain(socket, "h")
            };
            open(fake, words).soon().await
        }
    };
    let at = |name: &str| fake.dir.at(name);
    fs::write(at("file"), "").expect("a file");
    let mut pipe = exec::command("mkfifo", &Env::from_process());
    assert!(started(pipe.arg(at("pipe"))).wait().expect("mkfifo").success());
    for (file, text) in [
        (at("none"), "identity file not found: [dir]/none"),
        (at("file/key"), "identity file not found: [dir]/file/key"),
        (fake.dir.path.clone(), "identity file is not a regular file: [dir]"),
        (at("pipe"), "identity file is not a regular file: [dir]/pipe"),
    ] {
        assert_eq!(with(file).soon().await, Err(text.into()));
    }
    assert!(fake.calls().is_empty());
    // A link to a key is followed, and a key that nobody may read is not read.
    symlink(at("file"), at("link")).expect("a link");
    let locked = std::os::unix::fs::PermissionsExt::from_mode(0o000);
    fs::set_permissions(at("file"), locked).expect("the mode");
    assert_eq!(with(at("link")).soon().await, Ok(None));
    assert_eq!(fake.steps(), ["exit", "-M", "check"]);
}

#[tokio::test]
async fn the_pid_of_the_connection_comes_from_its_check_and_its_exit_ends_it() {
    let fake = Fake::new(&[("PROCESS", STAYS)]);
    let socket = &fake.socket;
    let pid = open(&fake, plain(socket, "web1"))
        .soon()
        .await
        .expect("a connection")
        .expect("a pid");
    assert!(pid_alive(pid));
    assert!(
        command_line(pid)
            .expect("its words")
            .ends_with(&format!("ControlPath={socket}"))
    );
    close_master(socket, "web1", Some(pid), &fake.env, CloseTimes::default())
        .soon()
        .await;
    until("the end of the connection", || !pid_alive(pid)).await;
    assert!(fs::metadata(socket).is_err());
}

#[tokio::test]
async fn an_exit_that_hangs_is_followed_by_a_stop_of_the_pid() {
    let mut fake = Fake::new(&[("PROCESS", STAYS)]);
    let socket = fake.socket.clone();
    let pid = open(&fake, plain(&socket, "web1"))
        .soon()
        .await
        .expect("a connection")
        .expect("a pid");
    fake.set("HANG", "1");
    // Without the pid the process stays, and only the socket goes.
    close_master(&socket, "web1", None, &fake.env, times(300, 200, 200))
        .soon()
        .await;
    assert!(fs::metadata(&socket).is_err() && pid_alive(pid));
    close_master(&socket, "web1", Some(pid), &fake.env, times(300, 200, 2000))
        .soon()
        .await;
    until("the end of the connection", || !pid_alive(pid)).await;
}

/// A process of a test whose command line holds the word; it is killed at the end.
struct Holder(Child);

impl Holder {
    fn new(script: &str, word: &str) -> Self {
        let mut shell = exec::command("/bin/sh", &Env::from_process());
        shell
            .args(["-c", &format!("{script}; echo ready; {STAYS}"), word])
            .stdin(Stdio::null())
            .stdout(Stdio::piped());
        let mut child = started(&mut shell);
        let mut ready = String::new();
        let out = child.stdout.take().expect("its output");
        BufReader::new(out).read_line(&mut ready).expect("a line");
        assert_eq!(ready, "ready\n");
        Holder(child)
    }

    fn pid(&self) -> i32 {
        i32::try_from(self.0.id()).expect("a pid")
    }

    fn runs(&mut self) -> bool {
        self.0.try_wait().expect("its state").is_none()
    }
}

impl Drop for Holder {
    fn drop(&mut self) {
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

#[tokio::test]
async fn only_a_process_that_holds_the_socket_is_signalled() {
    let fake = Fake::new(&[]);
    let socket = &fake.socket;
    let short = times(2000, 100, 100);
    for word in [
        "nothing-here".into(),
        format!("ControlPath={socket}0"),
        format!("ControlPath=/elsewhere{socket}"),
    ] {
        let mut other = Holder::new(":", &word);
        fs::write(socket, "").expect("a socket");
        close_master(socket, "web1", Some(other.pid()), &fake.env, short)
            .soon()
            .await;
        assert!(fs::metadata(socket).is_err());
        assert!(other.runs(), "{word}");
    }
    let mut own = Holder::new(":", &format!("ControlPath={socket}"));
    for pid in [0, -1, -own.pid()] {
        close_master(socket, "web1", Some(pid), &fake.env, short).soon().await;
        assert!(own.runs());
    }
    stop_master(own.pid(), socket, short).soon().await;
    assert!(!own.runs());
    // It is a process that ended and that nobody waited for, or none.
    stop_master(own.pid(), socket, short).soon().await;
}

#[tokio::test]
async fn a_process_that_outlives_sigterm_gets_sigkill_while_it_holds_the_socket() {
    let dir = Scratch::new();
    let socket = dir.at("ssh-web1");
    let word = format!("ControlPath={socket}");
    let mut stubborn = Holder::new("trap '' TERM", &word);
    stop_master(stubborn.pid(), &socket, times(0, 100, 300)).soon().await;
    assert_eq!(stubborn.0.wait().expect("the end").signal(), Some(libc::SIGKILL));
    // One that is another program after SIGTERM is not the connection any more.
    let mut renamed = Holder::new("trap 'exec sleep 60' TERM", &word);
    stop_master(renamed.pid(), &socket, times(0, 100, 1000)).soon().await;
    assert!(renamed.runs());
    assert_eq!(command_line(renamed.pid()).as_deref(), Some("sleep 60"));
}

#[tokio::test]
async fn stale_sockets_are_closed_and_other_files_are_left() {
    let fake = Fake::new(&[]);
    let folder = fake.dir.dir("s");
    let own = [
        paths::REVIEW_SOCKET_NAME,
        paths::CALL_SOCKET_NAME,
        paths::CONTROL_SOCKET_NAME,
        paths::ASK_SOCKET_NAME,
    ];
    for name in own.into_iter().chain(["ssh-a", "tnl-b", "kube-c.pid", "ssh-a.err"]) {
        fs::write(format!("{folder}/{name}"), "").expect("a file");
    }
    close_stale_sockets(&folder, &fake.env).soon().await;
    let exit = |name: &str| {
        let socket = format!("{folder}/{name}");
        ["-S", &socket, "-O", "exit", "stale"].map(str::to_owned).to_vec()
    };
    assert_eq!(fake.calls(), [exit("ssh-a"), exit("tnl-b")]);
    assert_eq!(world::names(&folder).len(), 6);
    close_stale_sockets(&fake.dir.at("none"), &fake.env).soon().await;
}

// test/ssh-master-askpass.test.js

#[tokio::test]
async fn the_password_question_gets_the_value_and_no_word_or_variable_holds_it() {
    for step in ["password", "kbdint", "kbdint84"] {
        let mut fake = Fake::new(&[("ASK", step)]);
        fake.set("ENV", &fake.dir.at("env"));
        let helper = Helper::new(&mut fake, None);
        let options = ["Port=2222".to_owned()];
        // With `batch` too the password stays on.
        let words = MasterOpen {
            options: &options,
            batch: true,
            ..plain(&fake.socket, "web1")
        };
        let opened = Saved::new(&helper).open(&fake, words).soon().await;
        assert_eq!(opened, Ok(Master::default()), "{step}");
        assert_eq!(helper.told(), ["worked web1"]);
        let login = Login {
            options: &options,
            password: true,
            ..Login::default()
        };
        assert_eq!(fake.masters(), [master_args(&fake.socket, "web1", &[], login)]);
        let env = env_of(&fake.dir.at("env"));
        assert_eq!(env["SSH_ASKPASS"], helper.server.program());
        // The one variable with the value is the stand-in's own: what the server takes for right.
        let with = env
            .iter()
            .filter(|(_, value)| value.contains(VALUE))
            .map(|(name, _)| name.as_str());
        assert_eq!(with.collect::<Vec<_>>(), ["KSPROXY_FAKE_PASSWORD"]);
        assert!(!read(&fake.dir.at("log")).contains(VALUE));
        assert_eq!(asked(&fake).len(), 1);
        assert!(asked(&fake)[0].starts_with("right "));
        // The token is worth nothing now.
        let line = js::stringify(&json!({ "token": env["KSPROXY_ASK_TOKEN"], "pid": 1, "prompt": "Password: " }));
        assert_eq!(
            world::raw(helper.server.socket(), &format!("{line}\n")).soon().await,
            ""
        );
    }
}

#[tokio::test]
async fn a_wrong_value_names_the_secret_and_marks_the_server() {
    let mut fake = Fake::new(&[("ASK", "password")]);
    let helper = Helper::new(&mut fake, None);
    let wrong = |helper| Saved {
        value: "wrong value",
        ..Saved::new(helper)
    };
    let failed = wrong(&helper)
        .open(&fake, plain(&fake.socket, "web1"))
        .soon()
        .await
        .expect_err("no login");
    assert_eq!(failed.error, after_it_got_text(Some(255), NAME));
    assert_eq!(
        (failed.gave_secret, helper.told()),
        (why(NAME), vec!["failed web1".to_owned()])
    );
    // A server that asks twice (PAM) got it once: the second question ends the ssh.
    fake.set("ASK", "kbdint password");
    let failed = wrong(&helper)
        .open(&fake, plain(&fake.socket, "web1"))
        .soon()
        .await
        .expect_err("no login");
    assert_eq!((failed.error, failed.gave_secret), (refused_text(NAME), why(NAME)));
    assert_eq!(
        asked(&fake),
        ["wrong alice@web1's password: ", "wrong (alice@web1) Password: "]
    );
    assert!(
        Saved::new(&helper)
            .open(&fake, plain(&fake.socket, "web1"))
            .soon()
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn a_key_that_is_enough_leaves_the_value_unused() {
    let mut fake = Fake::new(&[("ASK", "hostkey")]);
    let helper = Helper::new(&mut fake, always("yes"));
    let key = fake.dir.at("id_web1");
    fs::write(&key, "not a key\n").expect("a key");
    let words = MasterOpen {
        identity_file: Some(&key),
        ..plain(&fake.socket, "web1")
    };
    let opened = Saved::new(&helper)
        .open(&fake, words)
        .soon()
        .await
        .expect("a connection");
    assert_eq!(opened.unused_secrets, [NAME]);
    assert!(helper.told().is_empty());
    assert!(
        !fake.masters()[0]
            .iter()
            .any(|word| word.starts_with("PreferredAuthentications"))
    );
}

#[tokio::test]
async fn the_other_questions_go_to_the_owner_and_none_at_a_reconnect() {
    let mut fake = Fake::new(&[("ASK", "hostkey jump password")]);
    let seen: Arc<Mutex<Vec<bool>>> = Arc::default();
    let kept = seen.clone();
    let owner = other(move |text, jump, _| {
        kept.lock().expect("the questions").push(jump);
        async move { Answered::Text(if text.contains("jump1") { "jump horse 7" } else { "yes" }.into()) }
    });
    let helper = Helper::new(&mut fake, owner);
    assert!(
        Saved::new(&helper)
            .open(&fake, plain(&fake.socket, "web1"))
            .soon()
            .await
            .is_ok()
    );
    assert_eq!(*seen.lock().expect("the questions"), [false, true]);
    for steps in ["hostkey password", "jump password", "password code"] {
        fake.set("ASK", steps);
        let again = Saved {
            reconnect: true,
            ..Saved::new(&helper)
        };
        assert_eq!(again.error(&fake).soon().await, RECONNECT_CANNOT, "{steps}");
    }
    assert_eq!(seen.lock().expect("the questions").len(), 2);
    assert_eq!(helper.told(), ["worked web1"]);
}

#[tokio::test]
async fn enter_alone_at_the_password_of_a_jump_is_no_answer() {
    let mut fake = Fake::new(&[("ASK", "jump password")]);
    let helper = Helper::new(&mut fake, always(""));
    assert_eq!(Saved::new(&helper).error(&fake).soon().await, NOT_ANSWERED);
    assert!(asked(&fake).is_empty() && helper.told().is_empty());
}

#[tokio::test]
async fn a_helper_that_cannot_run_starts_no_ssh() {
    let mut fake = Fake::new(&[("ASK", "password")]);
    let gone = fake.dir.at("gone/ksproxy");
    let helper = Helper::with(&mut fake, None, &gone, 5000);
    let text = format!("the ssh helper cannot run in {}", fake.dir.at("session"));
    assert_eq!(Saved::new(&helper).error(&fake).soon().await, text);
    assert!(fake.masters().is_empty());
    helper.server.close().soon().await;
    assert_eq!(
        Saved::new(&helper).error(&fake).soon().await,
        "the ssh helper is closed"
    );
}

type Came = Arc<Mutex<Option<Stop>>>;

/// Questions that wait for their stop and give nothing then; the flag says that one came.
fn waiting() -> (Option<Arc<dyn ksp_ssh::askpass::Questions>>, Came) {
    let came: Came = Arc::default();
    let kept = came.clone();
    let owner = other(move |_, _, stop: Stop| {
        *kept.lock().expect("the stop") = Some(stop.clone());
        async move {
            let mut stop = stop;
            stop.wait_for(|on| *on).soon().await.ok();
            Answered::Nothing
        }
    });
    (owner, came)
}

fn came(stop: &Came) -> bool {
    stop.lock().expect("the stop").is_some()
}

fn is_stopped(stop: &Came) -> bool {
    stop.lock()
        .expect("the stop")
        .as_ref()
        .is_some_and(|stop| *stop.borrow())
}

#[tokio::test]
async fn a_stop_during_a_question_ends_the_question_before_the_clean_up() {
    let mut fake = Fake::new(&[("ASK", "hostkey password")]);
    fake.set("EXITWAIT", &fake.dir.at("hold"));
    let (owner, question) = waiting();
    let helper = Helper::new(&mut fake, owner);
    let (send, stop) = watch::channel(false);
    let saved = Saved {
        stop: Some(stop),
        ..Saved::new(&helper)
    };
    let opening = saved.error(&fake);
    let acting = async {
        until("the question", || came(&question)).await;
        // From now on the -O exit of the clean-up waits.
        fs::write(fake.dir.at("hold"), "").expect("a file");
        send.send_replace(true);
        until("the stop of the question", || is_stopped(&question)).await;
        until("the clean-up", || fake.steps().len() == 4).await;
        fs::remove_file(fake.dir.at("hold")).expect("the file");
    };
    assert_eq!(tokio::join!(opening.soon(), acting.soon()).0, "stopped");
    assert_eq!(fake.steps(), ["exit", "-M", "check", "exit"]);
    // Stopped before: no trial, no ssh.
    let (_send, stop) = watch::channel(true);
    let before = Saved {
        stop: Some(stop),
        ..Saved::new(&helper)
    };
    assert_eq!(before.error(&fake).soon().await, "stopped");
    assert_eq!(fake.masters().len(), 1);
}

#[tokio::test]
async fn a_stop_after_the_value_was_given_marks_nothing_and_leaves_no_ssh() {
    let mut fake = Fake::new(&[("ASK", "password hang")]);
    fake.set("PIDLOG", &fake.dir.at("pid"));
    let helper = Helper::new(&mut fake, None);
    for reconnect in [false, true] {
        fs::remove_file(fake.dir.at("pid")).ok();
        let (send, stop) = watch::channel(false);
        let saved = Saved {
            stop: Some(stop),
            reconnect,
            ..Saved::new(&helper)
        };
        let socket = fake.socket.clone();
        let opening = saved.open(&fake, plain(&socket, "web1"));
        let acting = async {
            until("the login", || {
                fs::metadata(fake.dir.at("pid")).is_ok_and(|stat| stat.len() > 1)
            })
            .await;
            send.send_replace(true);
        };
        let failed = tokio::join!(opening.soon(), acting.soon()).0.expect_err("a stop");
        assert_eq!((failed.error.as_str(), failed.gave_secret), ("stopped", None));
        let pid = read(&fake.dir.at("pid")).trim_end_matches('\n').parse().expect("a pid");
        until("the end of the ssh", || !pid_alive(pid)).await;
    }
    assert!(helper.told().is_empty());
}

#[tokio::test]
async fn a_stop_or_the_end_of_the_helper_ends_the_trial() {
    for close in [false, true] {
        let mut fake = Fake::new(&[("ASK", "password")]);
        let slow = fake.dir.script("ksproxy", "#!/bin/sh\nsleep 30\n");
        let helper = Helper::with(&mut fake, None, &slow, 5000);
        let (send, stop) = watch::channel(false);
        let saved = Saved {
            stop: Some(stop),
            ..Saved::new(&helper)
        };
        let began = Instant::now();
        let acting = async {
            sleep(Duration::from_millis(300)).await;
            if close {
                helper.server.close().soon().await;
            } else {
                send.send_replace(true);
            }
        };
        assert_eq!(tokio::join!(saved.error(&fake).soon(), acting.soon()).0, "stopped");
        assert!(began.elapsed() < Duration::from_secs(5));
        assert!(fake.masters().is_empty());
    }
}

#[tokio::test]
async fn the_end_of_the_helper_during_a_login_is_a_stop() {
    let mut fake = Fake::new(&[("ASK", "hostkey password")]);
    let (owner, question) = waiting();
    let helper = Helper::new(&mut fake, owner);
    let acting = async {
        until("the question", || came(&question)).await;
        helper.server.close().soon().await;
    };
    assert_eq!(
        tokio::join!(Saved::new(&helper).error(&fake).soon(), acting.soon()).0,
        "stopped"
    );
}

#[tokio::test]
async fn a_helper_that_finds_no_place_is_no_answer() {
    let mut fake = Fake::new(&[("ASK", "password")]);
    let own = helper_program(&fake.dir, "ksproxy");
    let helper = Helper::with(&mut fake, None, &own, 60_000);
    let mut idle = Vec::new();
    for _ in 0..MAX_ASK_CONNECTIONS {
        idle.push(
            UnixStream::connect(helper.server.socket())
                .soon()
                .await
                .expect("the socket"),
        );
    }
    assert_eq!(Saved::new(&helper).error(&fake).soon().await, HELPER_NO_ANSWER);
}

#[tokio::test]
async fn the_ways_out_before_a_question_keep_their_text() {
    let mut fake = Fake::new(&[("ASK", "password"), ("FAIL", "web1")]);
    let helper = Helper::new(&mut fake, None);
    assert_eq!(
        Saved::new(&helper).error(&fake).soon().await,
        "ssh exited with code 255"
    );
    let none = fake.dir.at("none");
    let words = MasterOpen {
        identity_file: Some(&none),
        ..plain(&fake.socket, "web1")
    };
    let failed = Saved::new(&helper).open(&fake, words).soon().await.expect_err("no key");
    assert_eq!(failed, OpenFailed::from(format!("identity file not found: {none}")));
    let ssh = fake.dir.at("no-ssh");
    fake.env.insert("KSPROXY_SSH".into(), ssh.clone());
    assert_eq!(
        Saved::new(&helper).error(&fake).soon().await,
        format!("spawn {ssh} ENOENT")
    );
}

/// An open whose ssh may take so many milliseconds.
fn limited(helper: &Helper, ms: u64) -> Saved<'_> {
    Saved {
        limit: Duration::from_millis(ms),
        ..Saved::new(helper)
    }
}

#[tokio::test]
async fn a_question_that_is_open_at_the_time_limit_was_not_answered() {
    let mut fake = Fake::new(&[("ASK", "hostkey password")]);
    let (owner, question) = waiting();
    let helper = Helper::new(&mut fake, owner);
    assert_eq!(limited(&helper, 1500).error(&fake).soon().await, NOT_ANSWERED);
    until("the stop of the question", || is_stopped(&question)).await;
}

// An ssh that lets SIGTERM pass gets SIGKILL 2 s later, which is not the helper's.
#[tokio::test]
async fn the_time_limit_without_a_question_keeps_the_text_of_the_code() {
    let mut fake = Fake::new(&[("ASK", "hang")]);
    let helper = Helper::new(&mut fake, None);
    assert_eq!(
        limited(&helper, 300).error(&fake).soon().await,
        "ssh exited with code null"
    );
}

#[tokio::test]
async fn the_time_limit_after_the_value_says_that_ssh_got_it() {
    let mut fake = Fake::new(&[("ASK", "password hang")]);
    let helper = Helper::new(&mut fake, None);
    let text = format!("ssh exited with code null after it got {NAME}; if the server refused it, replace it");
    assert_eq!(limited(&helper, 1500).error(&fake).soon().await, text);
}

#[tokio::test]
async fn an_ssh_that_may_not_ask_asks_nothing() {
    for step in ["hostkey", "password"] {
        let mut fake = Fake::new(&[("ASK", step)]);
        fake.set("ASKLOG", &fake.dir.at("asked"));
        let words = MasterOpen {
            batch: true,
            ..plain(&fake.socket, "web1")
        };
        assert_eq!(open(&fake, words).soon().await, Err("ssh exited with code 255".into()));
        assert!(asked(&fake).is_empty());
    }
}

// test/ssh-master-timing.test.js

#[tokio::test]
async fn a_stop_without_a_password_ends_the_ssh_and_a_connection_it_made() {
    let mut fake = Fake::new(&[("ASK", "hang")]);
    fake.set("PIDLOG", &fake.dir.at("pid"));
    let socket = fake.socket.clone();
    let stopped_when = |fake: &Fake, file: String| {
        let (env, socket) = (fake.env.clone(), socket.clone());
        async move {
            let (send, stop) = watch::channel(false);
            let words = MasterOpen {
                stop: Some(stop),
                batch: true,
                ..plain(&socket, "web1")
            };
            let acting = async {
                until("the ssh", || fs::metadata(&file).is_ok()).await;
                send.send_replace(true);
            };
            tokio::join!(Masters.open_master(words, &env).soon(), acting.soon()).0
        }
    };
    let failed = stopped_when(&fake, fake.dir.at("pid")).soon().await;
    assert_eq!(failed, Err("stopped".to_owned().into()));
    // During the check of a new connection.
    fake.set("ASK", "");
    fake.set("PROCESS", STAYS);
    fake.set("CHECKING", &fake.dir.at("checking"));
    let failed = stopped_when(&fake, fake.dir.at("checking")).soon().await;
    assert_eq!(failed, Err("stopped".to_owned().into()));
    assert!(fs::metadata(&socket).is_err());
    let mut pgrep = exec::command("pgrep", &Env::from_process());
    let asked = output(pgrep.args(["-f", &format!("ControlPath={socket}$")]));
    assert_eq!(String::from_utf8_lossy(&asked.stdout), "");
    // A stop whose sender is gone is none.
    let (send, stop) = watch::channel(false);
    drop(send);
    fake.env.remove("KSPROXY_FAKE_CHECKING");
    fake.env.remove("KSPROXY_FAKE_PROCESS");
    let words = MasterOpen {
        stop: Some(stop),
        ..plain(&socket, "web1")
    };
    assert_eq!(open(&fake, words).soon().await, Ok(None));
}

#[tokio::test]
async fn an_open_that_is_dropped_leaves_no_ssh() {
    let mut fake = Fake::new(&[("ASK", "hang")]);
    fake.set("PIDLOG", &fake.dir.at("pid"));
    let opening = tokio::time::timeout(Duration::from_millis(1500), open(&fake, plain(&fake.socket, "web1")));
    assert!(opening.soon().await.is_err());
    let pid: i32 = read(&fake.dir.at("pid")).trim_end_matches('\n').parse().expect("a pid");
    until("the end of the ssh", || signal(pid, 0).is_err()).await;
}

// The -M ended and its connection stays in the background: Node goes on to its check, here the open is dropped.
#[tokio::test]
async fn an_open_that_is_dropped_after_its_ssh_leaves_no_connection() {
    let mut fake = Fake::new(&[("PROCESS", STAYS)]);
    fake.set("CHECKING", &fake.dir.at("checking"));
    let pid: i32 = {
        let mut opening = std::pin::pin!(open(&fake, plain(&fake.socket, "web1")));
        let checking = until("the check", || fs::metadata(fake.dir.at("checking")).is_ok());
        tokio::select! {
            _ = &mut opening => panic!("it ended"),
            () = checking => {}
        }
        read(&fake.socket).parse().expect("a pid")
    };
    until("the end of the connection", || !pid_alive(pid)).await;
    until("the end of its socket", || fs::metadata(&fake.socket).is_err()).await;
}

/// A ksproxy of its own with a list of its programs (`started::open_list`), which this test program is when the test
/// below starts it: it opens a connection to the end, and starts one whose ssh waits in the middle of its login. Then
/// it ends, as at a second Ctrl-C.
#[tokio::test(flavor = "multi_thread")]
async fn a_ksproxy_that_ends() {
    let Ok(folder) = std::env::var("KSP_TEST_END") else {
        return;
    };
    exec::at_start();
    let mut env = Env::from_process();
    env.insert("KSPROXY_STATE_DIR".into(), folder.clone());
    let _list = started::open_list(&env).expect("a list");
    let list = || world::names(&format!("{folder}/started")).len();
    let at = |name: &str| format!("{folder}/{name}");
    let socket = at("ssh-one");
    let opened = Masters
        .open_master(plain(&socket, "web1"), &env)
        .soon()
        .await
        .expect("a connection");
    assert_eq!(list(), 1);
    // The end signals the pid only while it holds the socket that the list names.
    let file = format!("{folder}/started/{}", world::names(&format!("{folder}/started"))[0]);
    let kept = js::parse(&read(&file)).expect("JSON");
    assert_eq!(
        (&kept["programs"][0]["socket"], &kept["programs"][0]["pid"]),
        (&json!(socket), &json!(opened.pid))
    );
    // A close that did not end the connection leaves it in the list.
    let mut deaf = env.clone();
    deaf.insert("KSPROXY_FAKE_DEAF".into(), "1".into());
    close_master(&socket, "web1", None, &deaf, CloseTimes::default())
        .soon()
        .await;
    assert_eq!(list(), 1);
    fs::write(&socket, opened.pid.expect("a pid").to_string()).expect("the socket");
    close_master(&socket, "web1", opened.pid, &env, CloseTimes::default())
        .soon()
        .await;
    assert_eq!(list(), 0);
    let opened = Masters
        .open_master(plain(&socket, "web1"), &env)
        .soon()
        .await
        .expect("a connection");
    // A new connection takes the socket of one that no exit ended: both stay in the list.
    let taken = at("ssh-taken");
    let old = Masters
        .open_master(plain(&taken, "web1"), &deaf)
        .soon()
        .await
        .expect("a connection");
    let new = Masters
        .open_master(plain(&taken, "web1"), &deaf)
        .soon()
        .await
        .expect("a connection");
    fs::write(at("old"), old.pid.expect("a pid").to_string()).expect("a file");
    fs::write(at("new"), new.pid.expect("a pid").to_string()).expect("a file");
    fs::write(at("one"), opened.pid.expect("a pid").to_string()).expect("a file");
    fs::write(at("ask"), "hang").expect("the questions");
    env.insert("KSPROXY_FAKE_PIDLOG".into(), at("two"));
    let waiting = at("ssh-two");
    let opening = Masters.open_master(plain(&waiting, "web2"), &env);
    let ending = async {
        until("the login", || fs::metadata(at("two")).is_ok_and(|stat| stat.len() > 1)).await;
        started::exit(7);
    };
    let _ = tokio::join!(opening.soon(), ending.soon());
}

#[tokio::test]
async fn a_ksproxy_that_ends_leaves_no_ssh() {
    let mut fake = Fake::new(&[("PROCESS", STAYS)]);
    fake.env.insert("KSP_TEST_END".into(), fake.dir.path.clone());
    let own = std::env::current_exe().expect("this program");
    let words = ["--exact", "a_ksproxy_that_ends", "--nocapture"];
    let gave = world::run(own.to_str().expect("UTF-8"), &words, &fake.env, |_| {})
        .soon()
        .await;
    assert_eq!(gave.code, Some(7), "{}", gave.out);
    for name in ["one", "two", "old", "new"] {
        let pid = read(&fake.dir.at(name)).trim_end_matches('\n').parse().expect("a pid");
        until("the end of an ssh", || !pid_alive(pid)).await;
    }
}

/// As `a_ksproxy_that_ends`, but it ends while `ps` is asked for the start of a new connection.
#[tokio::test(flavor = "multi_thread")]
async fn a_ksproxy_that_ends_while_ps_answers() {
    let Ok(folder) = std::env::var("KSP_TEST_PS") else {
        return;
    };
    exec::at_start();
    let mut env = Env::from_process();
    env.insert("KSPROXY_STATE_DIR".into(), folder.clone());
    let _list = started::open_list(&env).expect("a list");
    let socket = format!("{folder}/ssh-web1");
    let ending = async {
        until("ps", || fs::metadata(format!("{folder}/ps-asked")).is_ok()).await;
        started::exit(7);
    };
    let _ = tokio::join!(Masters.open_master(plain(&socket, "web1"), &env).soon(), ending.soon());
}

#[tokio::test]
async fn a_connection_is_in_the_list_before_ps_answers() {
    let mut fake = Fake::new(&[("PROCESS", STAYS)]);
    fake.dir.dir("bin");
    let slow = format!(
        "#!/bin/sh\ncase \"$*\" in *lstart*) : > '{}'; sleep 2 ;; esac\nPATH=/usr/bin:/bin exec ps \"$@\"\n",
        fake.dir.at("ps-asked")
    );
    fake.dir.script("bin/ps", &slow);
    let path = format!("{}:{}", fake.dir.at("bin"), fake.env["PATH"]);
    fake.env.insert("PATH".into(), path);
    fake.env.insert("KSP_TEST_PS".into(), fake.dir.path.clone());
    let own = std::env::current_exe().expect("this program");
    let words = ["--exact", "a_ksproxy_that_ends_while_ps_answers", "--nocapture"];
    let gave = world::run(own.to_str().expect("UTF-8"), &words, &fake.env, |_| {})
        .soon()
        .await;
    assert_eq!(gave.code, Some(7), "{}", gave.out);
    let pid = read(&fake.socket).parse().expect("a pid");
    until("the end of the connection", || !pid_alive(pid)).await;
}

#[tokio::test]
async fn a_failed_check_ends_the_connection_too() {
    let mut fake = Fake::new(&[("PROCESS", STAYS), ("UNWELL", "1")]);
    fake.set("DEAF", "1");
    let seen = until("the connection", || {
        fs::metadata(&fake.socket).is_ok_and(|stat| stat.len() > 0)
    });
    let pid = async {
        seen.soon().await;
        read(&fake.socket).parse().expect("a pid")
    };
    let (opened, pid) = tokio::join!(open(&fake, plain(&fake.socket, "web1")).soon(), pid.soon());
    assert_eq!(opened, Err("the connection did not stay open".into()));
    until("the end of the connection", || !pid_alive(pid)).await;
    assert!(fs::metadata(&fake.socket).is_err());
}

// The exit does not work: only the pid that the check gives ends the connection.
#[tokio::test]
async fn a_stop_during_the_check_ends_the_connection_by_its_pid() {
    let mut fake = Fake::new(&[("PROCESS", STAYS), ("DEAF", "1")]);
    let checking = fake.dir.at("checking");
    fake.set("CHECKING", &checking);
    let (send, stop) = watch::channel(false);
    let words = MasterOpen {
        stop: Some(stop),
        ..plain(&fake.socket, "web1")
    };
    let acting = async {
        until("the check", || fs::metadata(&checking).is_ok()).await;
        send.send_replace(true);
        read(&fake.socket).parse().expect("a pid")
    };
    let (opened, pid) = tokio::join!(open(&fake, words).soon(), acting.soon());
    assert_eq!(opened, Err("stopped".into()));
    until("the end of the connection", || !pid_alive(pid)).await;
}

// The text of the login says that the server refused the value, but a stop came during the clean-up.
#[tokio::test]
async fn a_stop_during_the_clean_up_marks_no_server() {
    let mut fake = Fake::new(&[("ASK", "kbdint password")]);
    let (wait, start) = (fake.dir.at("exitwait"), fake.dir.at("masterwait"));
    fake.set("EXITWAIT", &wait);
    fake.set("MASTERWAIT", &start);
    fs::write(&start, "").expect("a file");
    let helper = Helper::new(&mut fake, None);
    let (send, stop) = watch::channel(false);
    let saved = Saved {
        value: "wrong value",
        stop: Some(stop),
        ..Saved::new(&helper)
    };
    let acting = async {
        // The ssh waits before its first question: so the exit of the clean-up is sure to find the file.
        until("the ssh", || fake.masters().len() == 1).await;
        fs::write(&wait, "").expect("a file");
        fs::remove_file(&start).expect("the file");
        let exits = || fake.steps().iter().filter(|step| *step == "exit").count();
        until("the clean-up", || exits() == 2).await;
        send.send_replace(true);
        fs::remove_file(&wait).expect("the file");
    };
    let (failed, ()) = tokio::join!(saved.open(&fake, plain(&fake.socket, "web1")).soon(), acting.soon());
    let failed = failed.expect_err("no login");
    assert_eq!((failed.error, failed.gave_secret), (refused_text(NAME), None));
    assert!(helper.told().is_empty());
}

/// A login whose question was asked, but whose value was not given.
struct AskedOnly(Env);

impl AskLogin for AskedOnly {
    fn name(&self) -> &str {
        NAME
    }
    fn program(&self) -> &str {
        "true"
    }
    fn env(&self) -> &Env {
        &self.0
    }
    fn started(&self, _: u32) {}
    fn stop(&self) -> Stop {
        watch::channel(false).1
    }
    fn result(&self) -> AskResult {
        AskResult {
            asked: true,
            ..AskResult::default()
        }
    }
    fn question_open(&self) -> bool {
        false
    }
    fn end(&self) {}
}

struct AsksOnly(Env);

impl Askpass for AsksOnly {
    fn login(&self, _: &str, _: &str, _: &str, _: bool) -> Result<Box<dyn AskLogin>, String> {
        Ok(Box::new(AskedOnly(self.0.clone())))
    }
    fn problem(&self, _: &Object, _: bool) -> Option<String> {
        None
    }
    fn worked(&self, _: &Object) {
        panic!("the value was not given");
    }
    fn failed(&self, _: &Object) {
        panic!("the value was not given");
    }
}

#[tokio::test]
async fn a_value_that_was_asked_for_is_not_called_unused() {
    let fake = Fake::new(&[]);
    let (way, askpass) = (way(), AsksOnly(fake.env.clone()));
    let words = MasterOpen {
        login: Some(PasswordLogin {
            askpass: &askpass,
            way: &way,
            value: VALUE,
            reconnect: false,
        }),
        ..plain(&fake.socket, "web1")
    };
    let opened = Masters
        .open_master(words, &fake.env)
        .soon()
        .await
        .expect("a connection");
    assert!(opened.unused_secrets.is_empty());
}

// The clean-up of an open that was dropped knows only the socket: the next open of that socket waits for its end.
#[tokio::test]
async fn an_open_right_after_one_that_was_dropped_keeps_its_connection() {
    let mut fake = Fake::new(&[("PROCESS", STAYS)]);
    let checking = fake.dir.at("checking");
    // Each check takes 0.6 s.
    fake.set("CHECKING", &checking);
    {
        let mut dropped = std::pin::pin!(open(&fake, plain(&fake.socket, "web1")));
        tokio::select! {
            _ = &mut dropped => panic!("it ended"),
            () = until("the check", || fs::metadata(&checking).is_ok()) => {}
        }
    }
    let pid = open(&fake, plain(&fake.socket, "web1"))
        .soon()
        .await
        .expect("a connection")
        .expect("a pid");
    sleep(Duration::from_millis(1500)).await;
    assert!(pid_alive(pid) && check_master(&fake.socket, "web1", &fake.env).soon().await);
    // So does a close; and an open that waits ends at its stop.
    let mut slow = fake.env.clone();
    slow.insert("KSPROXY_FAKE_EXITWAIT".into(), fake.dir.at("exitwait"));
    fs::write(fake.dir.at("exitwait"), "").expect("a file");
    let count = fake.steps().len();
    let (send, stop) = watch::channel(false);
    let words = MasterOpen {
        stop: Some(stop),
        ..plain(&fake.socket, "web1")
    };
    let acting = async {
        until("the exit", || fake.steps().len() == count + 1).await;
        let waiting = async { tokio::join!(open(&fake, words).soon(), async { send.send_replace(true) }.soon()).0 };
        assert_eq!(waiting.soon().await, Err("stopped".into()));
        assert_eq!(fake.steps().len(), count + 1, "nothing of it ran");
        fs::remove_file(fake.dir.at("exitwait")).expect("the file");
    };
    tokio::join!(
        close_master(&fake.socket, "web1", Some(pid), &slow, CloseTimes::default()).soon(),
        acting.soon()
    );
    until("the end of the connection", || !pid_alive(pid)).await;
}

// No check answers and no exit works: the process is found by the words of its ssh.
#[tokio::test]
async fn a_check_that_never_answers_ends_the_connection_too() {
    let mut fake = Fake::new(&[("PROCESS", "while :; do sleep 0.05; done # -M -N -f "), ("MUTE", "1")]);
    fake.set("DEAF", "1");
    // Another program, started before, whose line names -M and the socket too, as `less -M SOCKET` does.
    let mut shell = exec::command("/bin/sh", &fake.env);
    shell.args([
        "-c",
        STAYS,
        "less",
        "-M",
        &fake.socket,
        &format!("ControlPath={}", fake.socket),
    ]);
    let mut foreign = started(&mut shell);
    let pid = async {
        until("the connection", || {
            fs::metadata(&fake.socket).is_ok_and(|stat| stat.len() > 0)
        })
        .await;
        read(&fake.socket).parse().expect("a pid")
    };
    let (opened, pid) = tokio::join!(open(&fake, plain(&fake.socket, "web1")).soon(), pid.soon());
    assert_eq!(opened, Err("the connection did not stay open".into()));
    until("the end of the connection", || !pid_alive(pid)).await;
    assert!(foreign.try_wait().expect("its state").is_none(), "it was ended");
    foreign.kill().expect("its end");
    foreign.wait().expect("its end");
}

// An open that waits for its turn ends with its login, as when start ends.
#[tokio::test]
async fn an_open_that_waits_for_its_turn_ends_with_its_login() {
    let mut fake = Fake::new(&[]);
    let helper = Helper::new(&mut fake, None);
    let wait = fake.dir.at("exitwait");
    fs::write(&wait, "").expect("a file");
    let mut slow = fake.env.clone();
    slow.insert("KSPROXY_FAKE_EXITWAIT".into(), wait.clone());
    let acting = async {
        until("the exit", || fake.steps().len() == 1).await;
        let closing = async {
            sleep(Duration::from_millis(100)).await;
            helper.server.close().soon().await;
        };
        let failed = tokio::join!(Saved::new(&helper).error(&fake).soon(), closing.soon()).0;
        assert_eq!((failed.as_str(), fake.steps().len()), ("stopped", 1));
        fs::remove_file(&wait).expect("the file");
    };
    tokio::join!(
        close_master(&fake.socket, "web1", None, &slow, CloseTimes::default()).soon(),
        acting.soon()
    );
}

/// The helper of the run, with each login counted and its environment kept.
struct Counted<'a> {
    helper: &'a Helper,
    logins: Arc<Mutex<(usize, usize, Env)>>,
}

struct CountedLogin {
    login: Box<dyn AskLogin>,
    // A login may be ended more than once: it counts once.
    ended: std::sync::Once,
    logins: Arc<Mutex<(usize, usize, Env)>>,
}

impl Askpass for Counted<'_> {
    fn login(&self, target: &str, name: &str, value: &str, ask_owner: bool) -> Result<Box<dyn AskLogin>, String> {
        let login = self.helper.login(target, name, value, ask_owner)?;
        let mut logins = self.logins.lock().expect("the count");
        logins.0 += 1;
        logins.2 = login.env().clone();
        Ok(Box::new(CountedLogin {
            login,
            ended: std::sync::Once::new(),
            logins: self.logins.clone(),
        }))
    }
    fn problem(&self, way: &Object, reconnect: bool) -> Option<String> {
        self.helper.problem(way, reconnect)
    }
    fn worked(&self, way: &Object) {
        self.helper.worked(way);
    }
    fn failed(&self, way: &Object) {
        self.helper.failed(way);
    }
}

impl AskLogin for CountedLogin {
    fn name(&self) -> &str {
        self.login.name()
    }
    fn program(&self) -> &str {
        self.login.program()
    }
    fn env(&self) -> &Env {
        self.login.env()
    }
    fn started(&self, pid: u32) {
        self.login.started(pid);
    }
    fn stop(&self) -> Stop {
        self.login.stop()
    }
    fn result(&self) -> AskResult {
        self.login.result()
    }
    fn question_open(&self) -> bool {
        self.login.question_open()
    }
    fn end(&self) {
        self.ended.call_once(|| self.logins.lock().expect("the count").1 += 1);
        self.login.end();
    }
}

// test/ssh-master-askpass.test.js: the login is ended after every way out, and the ssh of an open has the environment
// of the login and no other.
#[tokio::test]
async fn every_login_is_ended_and_its_environment_is_that_of_the_ssh() {
    for (fail, missing_key, no_ssh) in [
        (false, false, false),
        (true, false, false),
        (false, true, false),
        (false, false, true),
    ] {
        let mut fake = Fake::new(&[("ASK", "password")]);
        fake.set("ENV", &fake.dir.at("env"));
        if fail {
            fake.set("FAIL", "web1");
        }
        let helper = Helper::new(&mut fake, None);
        if no_ssh {
            let gone = fake.dir.at("no-ssh");
            fake.env.insert("KSPROXY_SSH".into(), gone);
        }
        let counted = Counted {
            helper: &helper,
            logins: Arc::default(),
        };
        let none = fake.dir.at("none");
        let socket = fake.socket.clone();
        let way = way();
        let open = MasterOpen {
            identity_file: missing_key.then_some(none.as_str()),
            login: Some(PasswordLogin {
                askpass: &counted,
                way: &way,
                value: VALUE,
                reconnect: false,
            }),
            ..plain(&socket, "web1")
        };
        let opened = open_master_within(open, OPEN_LIMIT, &fake.env).soon().await;
        let case = (fail, missing_key, no_ssh);
        assert_eq!(opened.is_ok(), case == (false, false, false), "{case:?}");
        let logins = counted.logins.lock().expect("the count");
        assert_eq!(logins.0, logins.1, "{case:?}: every login is ended");
        if opened.is_ok() {
            assert_eq!(logins.0, 1);
            let given = env_of(&fake.dir.at("env"));
            // A shell sets some of its own.
            let own = |name: &str| ["PWD", "SHLVL", "OLDPWD", "_"].contains(&name);
            for (name, value) in logins.2.iter().filter(|(name, _)| !own(name)) {
                assert_eq!(given.get(name), Some(value), "{name}");
            }
            let more: Vec<&String> = given
                .keys()
                .filter(|name| !logins.2.contains_key(*name) && !own(name))
                .collect();
            assert!(more.is_empty(), "{more:?}");
        }
    }
}
