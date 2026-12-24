//! The open, the check, the state and the close of the kind, and the check of init, with a stand-in ssh: the cases of
//! test/ssh-password.test.js, ssh-init-run.test.js and the last one of ssh-master-pid.test.js.

use ksp_base::exec::{self, Options};
use ksp_base::login_texts::{RECONNECT_CANNOT, after_it_got_text};
use ksp_base::session::pid_alive;
use ksp_base::stand_ins::StandInFiles;
use ksp_base::traits::{CheckCtx, CommandCtx, Kind, OpenCtx, OpenFailed, Opened, Stop};
use ksp_base::{Env, Object, js};
use ksp_ssh::SshKind;
use ksp_ssh::init::{InitCheck, check_init_runs, init_check_args};
use ksp_ssh::master::{Masters, jump_prefix};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::watch;
use tokio::time::sleep;

mod common;
#[path = "common/world.rs"]
mod world;
use common::object;
use world::{Fake, Helper, NAME, Soon, VALUE, asked, env_of, until};

const NOT_RUN: &str = "init did not run the check command; its first entry must open a shell that reads commands, for example \"sudo su\"";

#[tokio::test]
async fn helper_process() {
    world::helper_process().await;
}

/// What a test gives to one open.
struct Ctx<'a> {
    helper: Option<&'a Helper>,
    value: Option<&'a str>,
    missing: Option<&'a str>,
    reconnect: bool,
    stop: Stop,
}

impl<'a> Ctx<'a> {
    fn new(helper: Option<&'a Helper>) -> Self {
        Ctx {
            helper,
            value: Some(VALUE),
            missing: None,
            reconnect: false,
            stop: watch::channel(false).1,
        }
    }

    fn again(helper: Option<&'a Helper>) -> Self {
        Ctx {
            reconnect: true,
            ..Self::new(helper)
        }
    }

    async fn open(self, fake: &Fake, target: &Value) -> Result<Opened, OpenFailed> {
        let secrets: Env = self
            .value
            .into_iter()
            .map(|v| (NAME.to_owned(), v.to_owned()))
            .collect();
        let missing: Option<BTreeMap<String, String>> = self.missing.map(|why| [(NAME.into(), why.into())].into());
        let socket = json!(fake.socket);
        let ctx = OpenCtx {
            env: &fake.env,
            session_dir: "",
            secret_files: &[],
            secret_files_problem: None,
            prepared: Some(&socket),
            secrets: &secrets,
            stop: self.stop,
            say: Arc::new(|_, _| {}),
            ssh: Arc::new(Masters),
            files: Arc::new(StandInFiles::default()),
            tunnel: None,
            login: None,
            on_refused: None,
            askpass: self.helper.map(|helper| helper as _),
            missing_secrets: missing.as_ref(),
            reconnect: self.reconnect,
            extra_ca_bundle: None,
            verbose: false,
            in_screen: false,
            checking: false,
        };
        SshKind.open(&object(target), ctx).soon().await
    }

    async fn fails(self, fake: &Fake, target: &Value) -> (String, Option<String>) {
        let failed = self
            .open(fake, target)
            .soon()
            .await
            .map(|_| ())
            .expect_err("no connection");
        (failed.error, failed.gave_secret)
    }
}

fn target(more: &Value) -> Value {
    let mut target = json!({ "kind": "ssh", "name": "web1", "host": "web1", "allow": ["uptime"] });
    for (key, value) in object(more) {
        target[key] = value;
    }
    target
}

fn with_password() -> Value {
    target(&json!({ "passwordEnv": NAME }))
}

fn holds(words: &[String], word: &str) -> bool {
    words.iter().any(|one| one == word)
}

#[tokio::test]
async fn a_target_opens_answers_and_closes_by_its_pid() {
    let mut fake = Fake::new(&[("PROCESS", "while :; do sleep 0.05; done")]);
    let target = target(&json!({}));
    let opened = Ctx::new(None)
        .open(&fake, &target)
        .soon()
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let pid = opened.extras["pid"]
        .as_i64()
        .and_then(|pid| i32::try_from(pid).ok())
        .expect("a pid");
    assert_eq!(
        js::stringify(&opened.extras.clone().into()),
        format!("{{\"socket\":\"{}\",\"pid\":{pid}}}", fake.socket)
    );
    assert!(opened.warn.is_none() && opened.unused_secrets.is_empty() && opened.notes.is_empty());
    // At the begin ssh may ask on the terminal, as ever.
    assert!(!fake.masters()[0].iter().any(|word| word.starts_with("BatchMode")));
    let mut record = object(&target);
    record.insert("socket".into(), fake.socket.clone().into());
    let checkup = |opened: Opened| {
        let env = fake.env.clone();
        async move {
            let ctx = CheckCtx {
                env: &env,
                secrets: &Env::new(),
                time_limit: Duration::from_secs(5),
                stop: watch::channel(false).1,
                opened: &opened,
                extra_ca_bundle: None,
            };
            let checkup = SshKind.doctor(ctx).soon().await;
            (checkup.ok, checkup.detail, checkup.way_out)
        }
    };
    let copy = |opened: &Opened| Opened {
        target: opened.target.clone(),
        extras: opened.extras.clone(),
        ..Opened::default()
    };
    assert_eq!(SshKind.state(&record, &fake.env).soon().await, "up");
    assert_eq!(checkup(copy(&opened)).soon().await, (true, "connected".into(), None));
    // test/doctor-hooks-core.test.js: the ssh program is missing, though the connection is there.
    let mut without = fake.env.clone();
    without.insert("KSPROXY_SSH".to_owned(), format!("{}-is-not-there", fake.socket));
    let at = copy(&opened);
    let ctx = CheckCtx {
        env: &without,
        secrets: &Env::new(),
        time_limit: Duration::from_secs(5),
        stop: watch::channel(false).1,
        opened: &at,
        extra_ca_bundle: None,
    };
    let gone = SshKind.doctor(ctx).soon().await;
    assert_eq!((gone.ok, gone.detail.as_str()), (false, "the connection is gone"));
    // A record without its host or its socket is not up, and nothing is asked.
    let count = fake.calls().len();
    assert_eq!(SshKind.state(&object(&target), &fake.env).soon().await, "down");
    assert_eq!(
        checkup(Opened::default()).soon().await,
        (false, "the connection is gone".into(), None)
    );
    SshKind.close(&Opened::default(), &fake.env).soon().await;
    assert_eq!(fake.calls().len(), count);
    fake.set("HANG", "1");
    let (began, env) = (Instant::now(), fake.env.clone());
    SshKind.close(&opened, &env).soon().await;
    assert!(began.elapsed() < Duration::from_secs(12));
    until("the end of the connection", || !pid_alive(pid)).await;
    assert!(fs::metadata(&fake.socket).is_err());
    assert_eq!(SshKind.state(&record, &fake.env).soon().await, "down");
}

#[tokio::test]
async fn stale_sockets_are_closed_without_a_line() {
    let fake = Fake::new(&[]);
    let folder = fake.dir.dir("s");
    fs::write(format!("{folder}/ssh-old"), "").expect("a socket");
    assert!(SshKind.reap_stale(&folder, &fake.env).soon().await.is_empty());
    assert_eq!(fake.steps(), ["exit"]);
}

#[tokio::test]
async fn a_target_that_is_not_whole_starts_nothing() {
    let fake = Fake::new(&[]);
    let fails = |more: Value| {
        let mut target = target(&more);
        if target["host"].is_null() {
            target.as_object_mut().expect("a target").shift_remove("host");
        }
        let fake = &fake;
        async move { Ctx::new(None).fails(fake, &target).soon().await.0 }
    };
    assert_eq!(fails(json!({ "host": null })).soon().await, "this target has no host");
    assert_eq!(fails(json!({ "jumps": [] })).soon().await, "jumps not usable");
    assert!(fails(json!({ "init": [] })).soon().await.starts_with("init: must be"));
    assert!(fake.calls().is_empty());
}

#[tokio::test]
async fn a_key_from_a_source_is_placed_for_the_ssh_that_logs_in() {
    let fake = Fake::new(&[]);
    // The stand-in of the private files writes none, and hides the path that it gives.
    let key = target(&json!({ "identityFile": "secret WEB1_KEY" }));
    let failed = Ctx::new(None).fails(&fake, &key).soon().await;
    assert_eq!(failed, ("identity file not found: [secret]".into(), None));
}

#[tokio::test]
async fn a_saved_password_logs_in_at_the_begin_and_at_a_reconnect() {
    let mut fake = Fake::new(&[("ASK", "password")]);
    fake.set("ENV", &fake.dir.at("env"));
    let helper = Helper::new(&mut fake, None);
    for ctx in [Ctx::new(Some(&helper)), Ctx::again(Some(&helper))] {
        let opened = ctx
            .open(&fake, &with_password())
            .soon()
            .await
            .unwrap_or_else(|e| panic!("{e:?}"));
        assert!(opened.warn.is_none() && opened.unused_secrets.is_empty());
        assert!(opened.extras.keys().eq(["socket", "pid"]));
        assert_eq!(env_of(&fake.dir.at("env"))["SSH_ASKPASS"], helper.server.program());
    }
    assert!(
        fake.masters()
            .iter()
            .all(|words| holds(words, "BatchMode=no") && !holds(words, "BatchMode=yes"))
    );
    assert_eq!((asked(&fake).len(), helper.told().len()), (2, 2));
}

#[tokio::test]
async fn a_password_that_was_not_needed_is_a_warning() {
    let mut fake = Fake::new(&[]);
    let helper = Helper::new(&mut fake, None);
    let opened = Ctx::new(Some(&helper)).open(&fake, &with_password()).soon().await;
    let opened = opened.unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        opened.warn,
        world::why("WEB1_PASSWORD was not needed: ssh logged in without it")
    );
    assert_eq!(opened.unused_secrets, [NAME]);
}

#[tokio::test]
async fn a_password_that_the_server_refused_is_named() {
    let mut fake = Fake::new(&[("ASK", "password")]);
    let helper = Helper::new(&mut fake, None);
    for ctx in [Ctx::new(Some(&helper)), Ctx::again(Some(&helper))] {
        let wrong = Ctx {
            value: Some("wrong horse 17"),
            ..ctx
        };
        let failed = wrong.fails(&fake, &with_password()).soon().await;
        assert_eq!(failed, (after_it_got_text(Some(255), NAME), world::why(NAME)));
    }
    let long = "x".repeat(1100);
    let bad = Ctx {
        value: Some(&long),
        ..Ctx::new(Some(&helper))
    };
    let text = "WEB1_PASSWORD cannot be an ssh password: it has a line end or is longer than 1023 bytes";
    assert_eq!(bad.fails(&fake, &with_password()).soon().await, (text.into(), None));
    assert_eq!(fake.masters().len(), 2);
}

#[tokio::test]
async fn without_the_helper_or_the_field_the_ssh_is_the_one_of_before() {
    let mut fake = Fake::new(&[]);
    fake.set("ENV", &fake.dir.at("env"));
    assert!(Ctx::new(None).open(&fake, &with_password()).soon().await.is_ok());
    assert!(!fake.masters()[0].iter().any(|word| word.starts_with("BatchMode")));
    // At a reconnect it cannot ask.
    let helper = Helper::new(&mut fake, None);
    let plain = target(&json!({ "options": ["Port=2222"] }));
    assert!(Ctx::again(Some(&helper)).open(&fake, &plain).soon().await.is_ok());
    let words = &fake.masters()[1];
    assert!(holds(words, "BatchMode=yes") && holds(words, "Port=2222") && !holds(words, "BatchMode=no"));
    let env = env_of(&fake.dir.at("env"));
    assert_eq!(env["SSH_ASKPASS"], "/usr/bin/false");
    assert!(!env.contains_key("KSPROXY_ASK_TOKEN"));
}

#[tokio::test]
async fn without_the_value_the_key_alone_is_tried_and_asks_nothing() {
    let mut fake = Fake::new(&[]);
    fake.set("ENV", &fake.dir.at("env"));
    let helper = Helper::new(&mut fake, None);
    let key = fake.dir.at("id_web1");
    fs::write(&key, "not a key\n").expect("a key");
    let target = target(&json!({ "passwordEnv": NAME, "identityFile": key }));
    for reconnect in [true, false] {
        let without = || Ctx {
            value: None,
            missing: Some("WEB1_PASSWORD is not set"),
            reconnect,
            ..Ctx::new(Some(&helper))
        };
        fake.set("ASK", "");
        let opened = without()
            .open(&fake, &target)
            .soon()
            .await
            .unwrap_or_else(|e| panic!("{e:?}"));
        assert!(opened.warn.is_none() && opened.unused_secrets.is_empty());
        assert!(holds(fake.masters().last().expect("an ssh"), "BatchMode=yes"));
        assert_eq!(env_of(&fake.dir.at("env"))["SSH_ASKPASS"], "/usr/bin/false");
        // A key that is no longer enough: the text says why the password was not given.
        fake.set("ASK", "password");
        let text = "ssh exited with code 255; the key alone was tried: WEB1_PASSWORD is not set";
        assert_eq!(without().fails(&fake, &target).soon().await, (text.into(), None));
        assert!(asked(&fake).is_empty());
    }
    // With the value the key comes first, and no method is forced.
    assert!(Ctx::again(Some(&helper)).open(&fake, &target).soon().await.is_ok());
    let words = fake.masters().pop().expect("an ssh");
    assert!(holds(&words, "BatchMode=no") && holds(&words, &key));
    assert!(!words.iter().any(|word| word.starts_with("PreferredAuthentications")));
}

#[tokio::test]
async fn a_stop_ends_the_ssh_of_a_reconnect() {
    let mut fake = Fake::new(&[("ASK", "hang")]);
    fake.set("PIDLOG", &fake.dir.at("pid"));
    let (send, stop) = watch::channel(false);
    let ctx = Ctx {
        stop,
        ..Ctx::again(None)
    };
    let target = target(&json!({}));
    let acting = async {
        until("the ssh", || {
            fs::metadata(fake.dir.at("pid")).is_ok_and(|stat| stat.len() > 1)
        })
        .await;
        send.send_replace(true);
    };
    assert_eq!(
        tokio::join!(ctx.fails(&fake, &target).soon(), acting.soon()).0,
        ("stopped".into(), None)
    );
    let pid = world::read(&fake.dir.at("pid"))
        .trim_end_matches('\n')
        .parse()
        .expect("a pid");
    until("the end of the ssh", || !pid_alive(pid)).await;
}

// init

#[tokio::test]
async fn a_target_with_init_opens_only_when_init_runs() {
    let mut fake = Fake::new(&[("PROCESS", "while :; do sleep 0.05; done")]);
    let target = target(&json!({ "init": ["sudo su", "cd /var/log"], "jumps": ["ssh deploy@192.0.2.20"] }));
    assert!(Ctx::new(None).open(&fake, &target).soon().await.is_ok());
    let prefix = jump_prefix(target.get("jumps")).expect("a prefix");
    let words = init_check_args(&fake.socket, "web1", &prefix, "sudo su");
    assert_eq!(fake.calls().last(), Some(&words));
    assert!(world::read(&fake.dir.at("log")).ends_with("input cd /var/log && echo ksproxy-init-ok\n"));
    // When it fails the connection is closed again.
    fake.set("REPLY", "echo 'sudo: a password is required' >&2; exit 1");
    let failed = Ctx::new(None).fails(&fake, &target).soon().await;
    assert_eq!(
        failed,
        ("init failed with code 1: sudo: a password is required".into(), None)
    );
    assert_eq!(fake.steps().last().map(String::as_str), Some("exit"));
    assert!(fs::metadata(&fake.socket).is_err());
}

struct Init {
    fake: Fake,
    init: Vec<String>,
}

impl Init {
    fn new() -> Self {
        let fake = Fake::new(&[]);
        fs::write(&fake.socket, "").expect("a socket");
        Init {
            fake,
            init: vec!["sudo su".into(), "cd /var/log".into()],
        }
    }

    async fn check(&self, stop: Option<Stop>, ms: u64) -> Result<(), String> {
        let check = InitCheck {
            socket: &self.fake.socket,
            host: "deploy@bastion1.example.com",
            prefix: "",
            init: &self.init,
            stop,
            limit: Duration::from_millis(ms),
        };
        check_init_runs(check, &self.fake.env).soon().await
    }

    async fn replies(&mut self, script: &str) -> Result<(), String> {
        self.fake.set("REPLY", script);
        self.check(None, 10_000).soon().await
    }
}

#[tokio::test]
async fn only_a_line_that_is_the_answer_says_that_init_ran() {
    let mut init = Init::new();
    assert_eq!(init.check(None, 10_000).soon().await, Ok(()));
    for said in ["Last login\\nwelcome\\nksproxy-init-ok\\r\\nbye\\n", "ksproxy-init-ok"] {
        assert_eq!(
            init.replies(&format!("printf '{said}'; echo note >&2")).soon().await,
            Ok(()),
            "{said}"
        );
    }
    for script in [
        "echo 'echo ksproxy-init-ok'",
        "echo 'ksproxy-init-ok '",
        "echo xksproxy-init-ok",
        "printf 'ksproxy-init-ok\\r\\r\\n'",
        "echo ksproxy-init-ok >&2",
        ":",
    ] {
        assert_eq!(init.replies(script).soon().await, Err(NOT_RUN.into()), "{script}");
    }
}

#[tokio::test]
async fn a_failed_init_says_its_code_and_the_first_line() {
    let mut init = Init::new();
    let long = format!("init failed with code 1: {}…", "y".repeat(199));
    for (script, text) in [
        (
            "printf '\\n  \\n  sudo: a password is required  \\nmore\\n' >&2; exit 1",
            "init failed with code 1: sudo: a password is required",
        ),
        ("echo ksproxy-init-ok; exit 3", "init failed with code 3"),
        ("printf ' \\n\\t\\n' >&2; exit 2", "init failed with code 2"),
        ("printf '\\n%300s\\nmore\\n' '' | tr ' ' y >&2; exit 1", long.as_str()),
        (
            "printf '\\033[31mdenied\\n' >&2; exit 1",
            "init failed with code 1: \u{1b}[31mdenied",
        ),
        ("kill -KILL $$", "init was ended by signal SIGKILL"),
    ] {
        assert_eq!(init.replies(script).soon().await, Err(text.into()), "{script}");
    }
    fs::remove_file(&init.fake.socket).expect("the socket");
    let gone = format!(
        "init failed with code 255: Control socket connect({}): No such file or directory",
        init.fake.socket
    );
    assert_eq!(init.check(None, 10_000).soon().await, Err(gone));
    let ssh = init.fake.dir.at("no-ssh-here");
    init.fake.env.insert("KSPROXY_SSH".into(), ssh.clone());
    let text = format!("init could not start: spawn {ssh} ENOENT");
    assert_eq!(init.check(None, 10_000).soon().await, Err(text));
}

#[tokio::test]
async fn init_ends_at_its_time_limit_and_at_a_stop() {
    let mut init = Init::new();
    init.fake.set("REPLY", "exec sleep 60");
    let began = Instant::now();
    assert_eq!(
        init.check(None, 300).soon().await,
        Err("init did not finish in 0.3 seconds".into())
    );
    let (send, stop) = watch::channel(false);
    let acting = async {
        sleep(Duration::from_millis(200)).await;
        send.send_replace(true);
    };
    let checked = tokio::join!(init.check(Some(stop.clone()), 30_000).soon(), acting.soon()).0;
    assert_eq!(checked, Err("stopped".into()));
    assert_eq!(init.check(Some(stop), 30_000).soon().await, Err("stopped".into()));
    assert!(began.elapsed() < Duration::from_secs(10));
}

#[tokio::test]
async fn the_ssh_of_the_check_gets_the_small_environment() {
    let mut init = Init::new();
    init.fake.env.insert("SHOP_DB_PASSWORD".into(), "made-up".into());
    init.fake.env.insert("LANG".into(), "C".into());
    let file = init.fake.dir.at("env");
    assert_eq!(
        init.replies(&format!("env > '{file}'; echo ksproxy-init-ok"))
            .soon()
            .await,
        Ok(())
    );
    let env = env_of(&file);
    assert!(env.contains_key("PATH") && env.contains_key("LANG") && env.contains_key("KSPROXY_SSH"));
    let small = ["PATH", "HOME", "LANG", "LC_ALL", "TMPDIR"];
    assert!(
        env.keys()
            .all(|name| small.contains(&name.as_str()) || name.starts_with("KSPROXY_")),
        "{env:?}"
    );
}

#[tokio::test]
async fn with_a_real_shell_init_and_a_call_run_in_it() {
    let mut fake = Fake::new(&[("SHELL", "1")]);
    let check = |init: &[&str], fake: &Fake| {
        let init: Vec<String> = init.iter().map(|entry| (*entry).to_owned()).collect();
        let (env, socket) = (fake.env.clone(), fake.socket.clone());
        async move {
            let check = InitCheck {
                socket: &socket,
                host: "web1",
                prefix: "",
                init: &init,
                stop: None,
                limit: Duration::from_secs(10),
            };
            check_init_runs(check, &env).soon().await
        }
    };
    let call = |init: &[&str], fake: &Fake| {
        let target = object(&json!({ "name": "web1", "allow": ["pwd"], "init": init }));
        let env = fake.env.clone();
        async move {
            let decided = SshKind.decide(&target, &"pwd".into(), &env);
            let ctx = CommandCtx {
                dir: "/run/x",
                env: &env,
                session: &Object::new(),
                input: &Value::Null,
            };
            let spawn = SshKind.command(&target, &decided, &ctx).expect("a program");
            let args: Vec<&str> = spawn.args.iter().map(String::as_str).collect();
            let options = Options {
                input: spawn.input,
                ..Options::new(&spawn.env)
            };
            let ran = exec::run(&spawn.program, &args, options).soon().await;
            (ran.exit_code, String::from_utf8(ran.stdout).expect("UTF-8"))
        }
    };
    let folder = fake.dir.dir("work");
    let good = ["sh", &format!("cd {folder}")];
    assert_eq!(check(&good, &fake).soon().await, Ok(()));
    assert_eq!(call(&good, &fake).soon().await, (Some(0), format!("{folder}\n")));
    assert_eq!(check(&["true"], &fake).soon().await, Err(NOT_RUN.into()));
    let bad = ["sh", "cd /nope-192-0-2"];
    let failed = check(&bad, &fake).soon().await.expect_err("no such folder");
    assert!(
        failed.starts_with("init failed with code ") && failed.contains("nope-192-0-2"),
        "{failed}"
    );
    let (code, out) = call(&bad, &fake).soon().await;
    assert!(code != Some(0) && out.is_empty());
    fake.set("SHELL", "");
}

#[tokio::test]
async fn an_open_that_is_dropped_during_the_check_of_init_leaves_no_connection() {
    let mut fake = Fake::new(&[("PROCESS", "while :; do sleep 0.05; done"), ("REPLY", "exec sleep 60")]);
    fake.set("PIDLOG", &fake.dir.at("pid"));
    let with_init = target(&json!({ "init": ["true"] }));
    let pid: i32 = {
        let mut opening = std::pin::pin!(Ctx::new(None).open(&fake, &with_init));
        let checking = until("the check", || fs::metadata(fake.dir.at("pid")).is_ok());
        tokio::select! {
            _ = &mut opening => panic!("it ended"),
            () = checking => {}
        }
        fs::read_to_string(&fake.socket).unwrap().parse().unwrap()
    };
    until("the end of the connection", || !pid_alive(pid)).await;
    until("the end of its socket", || fs::metadata(&fake.socket).is_err()).await;
}

// At the begin of `start` the ssh that logs in gets no stop: Node lets it end by itself.
#[tokio::test]
async fn an_open_at_the_begin_gets_no_stop() {
    let fake = Fake::new(&[]);
    let (_send, stop) = watch::channel(true);
    let stopped = |ctx| Ctx {
        stop: stop.clone(),
        ..ctx
    };
    assert!(
        stopped(Ctx::new(None))
            .open(&fake, &target(&json!({})))
            .soon()
            .await
            .is_ok()
    );
    let again = stopped(Ctx::again(None)).fails(&fake, &target(&json!({}))).soon().await;
    assert_eq!(again, ("stopped".into(), None));
}

// The exit does not work: only the pid of the open ends the connection.
#[tokio::test]
async fn a_stop_during_init_ends_it_and_the_connection_by_its_pid() {
    let mut fake = Fake::new(&[("PROCESS", "while :; do sleep 0.05; done"), ("REPLY", "exec sleep 60")]);
    fake.set("DEAF", "1");
    fake.set("PIDLOG", &fake.dir.at("pid"));
    let (send, stop) = watch::channel(false);
    let ctx = Ctx { stop, ..Ctx::new(None) };
    let with_init = target(&json!({ "init": ["true"] }));
    let began = Instant::now();
    let acting = async {
        until("the check", || fs::metadata(fake.dir.at("pid")).is_ok()).await;
        send.send_replace(true);
        world::read(&fake.socket).parse().expect("a pid")
    };
    let (failed, pid) = tokio::join!(ctx.fails(&fake, &with_init).soon(), acting.soon());
    assert_eq!(failed, ("stopped".into(), None));
    assert!(!pid_alive(pid) && began.elapsed() < Duration::from_secs(10));
}

#[tokio::test]
async fn an_open_that_is_dropped_after_a_failed_init_leaves_no_connection() {
    let mut fake = Fake::new(&[("PROCESS", "while :; do sleep 0.05; done"), ("REPLY", "exit 1")]);
    fake.set("EXITWAIT", &fake.dir.at("exitwait"));
    fake.set("PIDLOG", &fake.dir.at("pid"));
    let start = fake.dir.at("masterwait");
    fake.set("MASTERWAIT", &start);
    fs::write(&start, "").unwrap();
    let with_init = target(&json!({ "init": ["true"] }));
    let pid: i32 = {
        let mut opening = std::pin::pin!(Ctx::new(None).open(&fake, &with_init));
        let closing = async {
            // The ssh waits: so the close is sure to find the file.
            until("the ssh", || fake.masters().len() == 1).await;
            fs::write(fake.dir.at("exitwait"), "").unwrap();
            fs::remove_file(&start).unwrap();
            until("the close", || {
                fake.steps().iter().filter(|step| *step == "exit").count() == 2
            })
            .await;
        };
        tokio::select! {
            _ = &mut opening => panic!("it ended"),
            () = closing => {}
        }
        world::read(&fake.socket).parse().unwrap()
    };
    fs::remove_file(fake.dir.at("exitwait")).unwrap();
    until("the end of the connection", || !pid_alive(pid)).await;
}

#[tokio::test]
async fn the_owner_is_asked_at_the_begin_and_never_at_a_reconnect() {
    let mut fake = Fake::new(&[("ASK", "hostkey password")]);
    let helper = Helper::new(&mut fake, world::always("yes"));
    assert!(
        Ctx::new(Some(&helper))
            .open(&fake, &with_password())
            .soon()
            .await
            .is_ok()
    );
    let failed = Ctx::again(Some(&helper)).fails(&fake, &with_password()).soon().await;
    assert_eq!(failed, (RECONNECT_CANNOT.into(), None));
}
