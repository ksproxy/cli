//! The helper of the saved ssh passwords of one project (`ksp_start::askpass`).

#[path = "support/fake.rs"]
mod fake;

use std::sync::Arc;

use fake::Folder;
use ksp_base::stand_ins::StandInTerminal;
use ksp_base::traits::{AskLogin, Askpass, OwnerTerminal, Typed};
use ksp_base::{Env, Object, paths};
use ksp_start::askpass::{AskpassWanted, open_askpass};
use ksp_start::routes::RouteList;
use ksp_start::targets::Selection;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn object(value: Value) -> Object {
    value.as_object().cloned().unwrap_or_default()
}

fn terminal() -> Arc<dyn OwnerTerminal> {
    Arc::new(StandInTerminal::new(Vec::new()))
}

fn ssh_selection(fields: Value) -> Selection {
    let kinds = ksp_kinds::all();
    let mut target = object(json!({ "name": "web1", "host": "web1.example.com", "allow": [] }));
    target.extend(object(fields));
    Selection {
        targets: vec![(kinds.shared("ssh").expect("ssh"), target)],
        ports: Vec::new(),
    }
}

// The environment of an ssh whose `-V` says `version`, and that logs each call.
fn env_with_version(folder: &Folder, version: &str) -> Env {
    let mut env = folder.env();
    let text = format!(
        "#!/bin/sh\necho \"$*\" >> {}\nprintf '%s\\n' '{version}' >&2\n",
        folder.at("ssh.log")
    );
    env.insert("KSPROXY_SSH".into(), folder.script("ssh", &text));
    for dir in [paths::socket_dir(&env).expect("sockets"), folder.at("session")] {
        paths::ensure_dir(&dir).expect("made");
    }
    env
}

struct Run {
    selection: Selection,
    routes: RouteList,
    clusters: Vec<Object>,
}

fn run(selection: Selection) -> Run {
    Run {
        selection,
        routes: Vec::new(),
        clusters: Vec::new(),
    }
}

async fn open(folder: &Folder, env: &Env, run: &Run) -> Option<ksp_start::askpass::AskpassRun> {
    let dir = folder.at("session");
    let wanted = AskpassWanted {
        env,
        session_dir: &dir,
        terminal: terminal(),
        selection: &run.selection,
        routes: &run.routes,
        clusters: &run.clusters,
    };
    open_askpass(wanted).await.expect("opens")
}

// An ssh, a tunnel of a kubernetes target, a route or a tunnel of a cluster that uses a saved password.
#[tokio::test(flavor = "multi_thread")]
async fn a_helper_is_opened_only_for_a_login_with_a_saved_password() {
    let folder = Folder::new();
    let env = env_with_version(&folder, "OpenSSH_9.6p1");
    assert!(open(&folder, &env, &run(ssh_selection(json!({})))).await.is_none());
    assert_eq!(folder.read("ssh.log"), "", "no ssh -V without the field");

    let with_route = Run {
        routes: vec![(
            "postgres:db1".into(),
            object(json!({ "host": "b1", "passwordEnv": "B1" })),
        )],
        ..run(ssh_selection(json!({})))
    };
    let with_cluster = Run {
        clusters: vec![object(json!({ "tunnel": { "passwordEnv": "B1" } }))],
        ..run(ssh_selection(json!({})))
    };
    let kubernetes = {
        let kinds = ksp_kinds::all();
        let target = object(json!({ "name": "k1", "tunnel": { "passwordEnv": "B1" } }));
        run(Selection {
            targets: vec![(kinds.shared("kubernetes").expect("kube"), target)],
            ports: Vec::new(),
        })
    };
    for wanted in [
        run(ssh_selection(json!({ "passwordEnv": "WEB1" }))),
        with_route,
        with_cluster,
        kubernetes,
    ] {
        let helper = open(&folder, &env, &wanted).await.expect("a helper");
        let program = folder.at("session/ssh-askpass");
        assert!(std::path::Path::new(&program).exists());
        helper.close().await;
        assert!(!std::path::Path::new(&program).exists(), "close removes it");
    }
}

fn way(target: &str, fields: Value) -> Object {
    let mut way = object(json!({ "name": target, "host": "web1.example.com", "passwordEnv": "WEB1_PASSWORD" }));
    way.extend(object(fields));
    way
}

async fn memory(folder: &Folder, version: &str) -> (Arc<dyn Askpass>, ksp_start::askpass::AskpassRun) {
    let env = env_with_version(folder, version);
    let helper = open(folder, &env, &run(ssh_selection(json!({ "passwordEnv": "WEB1" }))))
        .await
        .expect("a helper");
    (helper.askpass(), helper)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_is_skipped_after_a_login_that_failed_with_the_value_never_after_one_that_worked() {
    let folder = Folder::new();
    let (askpass, _helper) = memory(&folder, "OpenSSH_9.6p1").await;
    let first = way("web1", json!({ "options": ["User=a"] }));
    let same = way("web2", json!({ "options": ["user=a"] }));
    assert_eq!(askpass.problem(&first, false), None);
    askpass.failed(&first);
    askpass.failed(&same);
    let said = "not tried: an earlier login of web1 failed after it got WEB1_PASSWORD";
    assert_eq!(askpass.problem(&same, false).as_deref(), Some(said));
    // Another account on the same host is another server, and so is another port.
    for other in [
        json!({ "options": ["User=b"] }),
        json!({ "options": ["User=a", "Port=23"] }),
    ] {
        assert_eq!(askpass.problem(&way("web3", other), false), None);
    }
    // At a reconnect the value is looked up again and may be tried again.
    assert_eq!(askpass.problem(&same, true), None);

    let worked = way("web4", json!({ "options": ["User=w"] }));
    askpass.worked(&worked);
    askpass.failed(&worked);
    assert_eq!(askpass.problem(&worked, false), None);
    // A target without the field has no problem.
    assert_eq!(
        askpass.problem(&object(json!({ "name": "web5", "host": "h" })), false),
        None
    );
}

// The same name written in the old form and in credentials is one password.
#[tokio::test(flavor = "multi_thread")]
async fn the_old_form_and_a_reference_of_one_name_are_one_password() {
    let folder = Folder::new();
    let (askpass, _helper) = memory(&folder, "OpenSSH_9.6p1").await;
    let old = way("web1", json!({ "passwordEnv": "WEB1_PASSWORD" }));
    let reference = way("web2", json!({ "passwordEnv": "secret WEB1_PASSWORD" }));
    askpass.failed(&old);
    assert!(askpass.problem(&reference, false).is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn ssh_older_than_8_4_is_too_old_and_an_unreadable_version_is_not() {
    const OLD: &str = "a saved password needs OpenSSH 8.4 or later on this machine";
    for (version, too_old) in [
        ("OpenSSH_7.9p1", true),
        ("OpenSSH_8.3p1", true),
        ("OpenSSH_8.4p1", false),
        ("OpenSSH_10.0p2", false),
        ("something else", false),
    ] {
        let folder = Folder::new();
        let (askpass, _helper) = memory(&folder, version).await;
        let expected = too_old.then_some(OLD);
        assert_eq!(
            askpass.problem(&way("web1", json!({})), false).as_deref(),
            expected,
            "{version}"
        );
        assert_eq!(
            askpass.problem(&way("web1", json!({})), true).as_deref(),
            expected,
            "{version}"
        );
        assert_eq!(folder.read("ssh.log"), "-V\n", "looked at once");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_login_of_the_helper_asks_the_terminal_only_when_the_owner_can_be_asked() {
    let folder = Folder::new();
    let (askpass, helper) = memory(&folder, "OpenSSH_9.6p1").await;
    let login = askpass
        .login("web1", "WEB1_PASSWORD", "made-up-value", true)
        .expect("a login");
    assert_eq!(login.name(), "WEB1_PASSWORD");
    assert_eq!(
        login.env().get("SSH_ASKPASS").map(String::as_str),
        Some(folder.at("session/ssh-askpass").as_str())
    );
    let other = askpass
        .login("web1", "WEB1_PASSWORD", "made-up-value", false)
        .expect("a login");
    assert_eq!(other.name(), "WEB1_PASSWORD");
    helper.close().await;
    let closed = askpass.login("web1", "WEB1_PASSWORD", "made-up-value", true);
    assert_eq!(closed.err().as_deref(), Some("the ssh helper is closed"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_helper_that_cannot_start_is_an_error_and_a_dropped_one_leaves_nothing() {
    let folder = Folder::new();
    let env = env_with_version(&folder, "OpenSSH_9.6p1");
    let wanted = run(ssh_selection(json!({ "passwordEnv": "WEB1" })));
    let missing = folder.at("no/such/folder");
    let failed = open_askpass(AskpassWanted {
        env: &env,
        session_dir: &missing,
        terminal: terminal(),
        selection: &wanted.selection,
        routes: &wanted.routes,
        clusters: &wanted.clusters,
    })
    .await;
    assert!(failed.is_err());
    let helper = open(&folder, &env, &wanted).await.expect("a helper");
    drop(helper);
    assert!(!std::path::Path::new(&folder.at("session/ssh-askpass")).exists());
}

// One question of the ssh of a login to the socket of its helper, and what comes back.
async fn ask(login: &dyn AskLogin, question: &str) -> String {
    let env = login.env();
    let message = json!({ "token": env["KSPROXY_ASK_TOKEN"], "pid": 10, "prompt": question });
    let mut stream = tokio::net::UnixStream::connect(&env["KSPROXY_ASK_SOCKET"])
        .await
        .expect("the socket");
    let line = format!("{}\n", ksp_base::js::stringify(&message));
    stream.write_all(line.as_bytes()).await.ok();
    let mut got = String::new();
    let read = stream.read_to_string(&mut got);
    tokio::time::timeout(std::time::Duration::from_secs(60), read)
        .await
        .expect("an answer")
        .ok();
    got
}

// At a reconnect the owner cannot be asked: another question of ssh gets no answer and reaches no terminal.
#[tokio::test(flavor = "multi_thread")]
async fn a_question_reaches_the_terminal_only_at_a_login_that_may_ask() {
    const HOST_KEY: &str = "Are you sure you want to continue connecting (yes/no/[fingerprint])? ";
    let folder = Folder::new();
    let env = env_with_version(&folder, "OpenSSH_9.6p1");
    let wanted = run(ssh_selection(json!({ "passwordEnv": "WEB1" })));
    for may_ask in [false, true] {
        let terminal = Arc::new(StandInTerminal::new([Typed::Text("yes".into())]));
        let helper = open_askpass(AskpassWanted {
            env: &env,
            session_dir: &folder.at("session"),
            terminal: terminal.clone(),
            selection: &wanted.selection,
            routes: &wanted.routes,
            clusters: &wanted.clusters,
        })
        .await
        .expect("opens")
        .expect("a helper");
        let login = helper
            .askpass()
            .login("web1", "WEB1_PASSWORD", "made-up-value", may_ask)
            .expect("a login");
        login.started(10);
        let got = ask(&*login, HOST_KEY).await;
        assert_eq!(got.contains("yes"), may_ask, "{got}");
        assert_eq!(!terminal.said().is_empty(), may_ask, "{:?}", terminal.said());
        helper.close().await;
    }
}
