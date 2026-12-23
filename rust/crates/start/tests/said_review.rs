//! test/review-start.test.js: the review service of a start, with a stand-in of the model on 127.0.0.1.
//!
//! Not here: "a stop that arrives while the review service starts closes it and writes no session" (no test can act at
//! that moment from outside), the `fatal` way of "every way of stopping" (a fatal error is a panic in Rust, which is no
//! event of the process), the second way of a service that cannot start (one that throws at once) and the count of
//! listeners of the process.

#[path = "support/fake.rs"]
mod fake;
#[path = "support/kubectl_rows.rs"]
mod kubectl;
#[path = "said_support/mod.rs"]
mod said_support;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/term.rs"]
mod term;

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ksp_base::traits::Reviewed;
use ksp_base::{js, paths};
use ksp_start::signals::Signal;
use ksp_start::start::{Host, StartOptions};
use ksp_start::targets::Named;
use serde_json::{Value, json};

use said_support::*;
use session::{Running, World};

const KEY: &str = "k-123";
const POLICY: &str = "read only";

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Asked {
    path: String,
    authorization: Option<String>,
    body: Value,
}

#[derive(Default)]
struct Model {
    seen: Mutex<Vec<Asked>>,
    /// No answer: the connection is held until its client ends it.
    hold: AtomicBool,
    /// A held connection that its client ended.
    stopped: AtomicBool,
}

struct Provider {
    model: Arc<Model>,
    address: String,
}

fn provider() -> Provider {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a port");
    let address = listener.local_addr().expect("an address").to_string();
    let model = Arc::new(Model::default());
    let shared = model.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { return };
            let model = shared.clone();
            std::thread::spawn(move || answer(stream, &model));
        }
    });
    Provider { model, address }
}

fn answer(stream: std::net::TcpStream, model: &Model) {
    let mut reader = BufReader::new(stream);
    let mut first = String::new();
    reader.read_line(&mut first).ok();
    let path = first.split(' ').nth(1).unwrap_or_default().to_owned();
    let (mut length, mut authorization) = (0, None);
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).unwrap_or(0) == 0 {
            return;
        }
        if js::trim_end(&header).is_empty() {
            break;
        }
        if let Some((name, value)) = js::trim_end(&header).split_once(':') {
            match name.to_ascii_lowercase().as_str() {
                "content-length" => length = js::trim(value).parse().unwrap_or(0),
                "authorization" => authorization = Some(js::trim(value).to_owned()),
                _ => {}
            }
        }
    }
    let mut body = vec![0; length];
    if reader.read_exact(&mut body).is_err() {
        return;
    }
    let body = js::parse(&String::from_utf8_lossy(&body)).unwrap_or_default();
    lock(&model.seen).push(Asked {
        path,
        authorization,
        body,
    });
    if model.hold.load(Ordering::SeqCst) {
        // The end of the connection, or a reset of it.
        let mut rest = Vec::new();
        reader.read_to_end(&mut rest).ok();
        model.stopped.store(true, Ordering::SeqCst);
        return;
    }
    let content = js::stringify(&json!({"verdict": "allow", "certainty": "sure", "reason": "fine"}));
    let answer = js::stringify(&json!({"choices": [{"message": {"content": content}}]}));
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        answer.len()
    );
    reader.get_mut().write_all(format!("{head}{answer}").as_bytes()).ok();
}

impl Provider {
    fn count(&self) -> usize {
        lock(&self.model.seen).len()
    }

    // The path, the authorization, the model and what it was asked about, of the request at `at`.
    fn request(&self, at: usize) -> (String, Option<String>, String, Value) {
        let seen = lock(&self.model.seen);
        let one = &seen[at];
        let subject = one.body["messages"][1]["content"].as_str().expect("a text");
        (
            one.path.clone(),
            one.authorization.clone(),
            js::to_text(&one.body["model"]),
            js::parse(subject).expect("JSON"),
        )
    }
}

struct Made {
    world: World,
    provider: Provider,
    project: String,
}

fn ssh_target(name: &str, review: Option<&str>) -> Value {
    let mut target = json!({"name": name, "host": format!("{name}.example.com"), "allow": ["uptime"]});
    if let Some(reviewer) = review {
        target["review"] = json!({"reviewer": reviewer, "policy": POLICY});
    }
    target
}

fn three() -> Value {
    json!([
        ssh_target("web1", Some("r1")),
        ssh_target("web2", Some("r2")),
        ssh_target("web3", None)
    ])
}

// `reviewWorld`: these targets, and the reviewers r1 with a key, r2 whose variable is not set and r3 that needs none.
fn made(mut inventory: Value, more: &[(&str, &str)], reviewer: Value) -> Made {
    let provider = provider();
    let mut world = world(json!({}));
    echo_ssh(&mut world);
    let base = format!("http://{}/v1", provider.address);
    let mut first = json!({"baseUrl": base, "model": "test-model", "keyEnv": "TEST_REVIEW_KEY"});
    for (key, value) in reviewer.as_object().cloned().unwrap_or_default() {
        first[&key] = value;
    }
    inventory["reviewers"] = json!({"r1": first,
        "r2": {"baseUrl": base, "model": "test-model", "keyEnv": "TEST_MISSING_KEY"},
        "r3": {"baseUrl": base, "model": "test-model"}});
    let project = world.folder.at("proj");
    std::fs::create_dir_all(&project).expect("the folder");
    std::fs::write(format!("{project}/a.txt"), "hello a\n").expect("written");
    if let Some(local) = inventory.get_mut("local").and_then(Value::as_array_mut) {
        for entry in local {
            if entry.get("cwd").is_none() {
                entry["cwd"] = project.clone().into();
            }
        }
    }
    std::fs::write(world.folder.at("c/inventory.json"), js::stringify(&inventory)).expect("written");
    world.env.insert("TEST_REVIEW_KEY".into(), KEY.into());
    world.env.remove("TEST_MISSING_KEY");
    for (name, value) in more {
        world.env.insert((*name).into(), (*value).into());
    }
    Made {
        world,
        provider,
        project,
    }
}

fn plain() -> Made {
    made(json!({"ssh": three()}), &[], json!({}))
}

fn only(kinds: &[(&str, &[&str])]) -> StartOptions {
    let of = |(kind, names): &(&str, &[&str])| {
        let names = names.iter().map(|name| (*name).to_owned()).collect();
        ((*kind).to_owned(), names)
    };
    StartOptions {
        named: Named {
            kinds: kinds.iter().map(of).collect(),
            ports: None,
        },
        ..StartOptions::default()
    }
}

impl Made {
    async fn begin(&self, kinds: &[(&str, &[&str])]) -> Running {
        self.begin_with(kinds, |_| {}).await
    }

    async fn begin_with(&self, kinds: &[(&str, &[&str])], adjust: impl FnOnce(&mut Host)) -> Running {
        let run = session::run(&self.world.env, only(kinds), adjust);
        run.ready().await;
        run
    }

    fn socket(&self) -> String {
        paths::review_socket_path(&self.world.env).expect("the socket")
    }

    fn socket_there(&self) -> bool {
        std::fs::metadata(self.socket()).is_ok()
    }

    fn targets(&self) -> Vec<Value> {
        let session = self.world.session().expect("the session");
        session["targets"].as_array().expect("targets").clone()
    }

    async fn exec(&self, tool: &str, args: Value) -> (bool, String) {
        call(&self.world.env, &ksp_kinds::all(), tool, args).await
    }

    async fn ssh(&self, server: &str, command: &str) -> (bool, String) {
        self.exec("ssh_exec", json!({"server": server, "command": command}))
            .await
    }

    fn secrets(&self) -> [String; 3] {
        [KEY.to_owned(), POLICY.to_owned(), self.provider.address.clone()]
    }

    // None of these is in a file under the folder.
    fn nowhere(&self, folder: &str, needles: &[String]) {
        let mut folders = vec![std::path::PathBuf::from(folder)];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                let kind = entry.file_type().expect("a type");
                if kind.is_dir() {
                    folders.push(entry.path());
                } else if kind.is_file() {
                    let text = String::from_utf8_lossy(&std::fs::read(entry.path()).unwrap_or_default()).into_owned();
                    for needle in needles {
                        assert!(!text.contains(needle), "{needle} found in {:?}", entry.path());
                    }
                }
            }
        }
    }

    // What asking the review socket for web1 gives.
    async fn asked_after(&self) -> Option<String> {
        let subject = json!({"kind": "ssh", "name": "web1", "argv": ["df"]});
        let wait = Duration::from_secs(10);
        match ksp_wire::review::ask_review(&self.socket(), &subject, wait, None).await {
            Reviewed::Not { short } => Some(short),
            Reviewed::Approved { .. } => None,
        }
    }
}

async fn stop(run: Running) -> (String, String) {
    let (code, out, err) = run.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    (out, err)
}

const NOT_AVAILABLE: &str = "review not available";

#[tokio::test(flavor = "multi_thread")]
async fn only_the_reviewed_target_with_a_key_has_review_and_nothing_secret_is_in_the_session_folder() {
    let made = plain();
    let run = made.begin(&[("ssh", &["web1", "web2", "web3"])]).await;
    let targets = made.targets();
    let reviews: Vec<(String, Option<Value>)> = targets
        .iter()
        .map(|t| (js::to_text(&t["name"]), t.get("review").cloned()))
        .collect();
    let of = |name: &str, review: Option<Value>| (name.to_owned(), review);
    assert_eq!(
        reviews,
        [of("web1", Some(true.into())), of("web2", None), of("web3", None)]
    );
    assert!(targets[0].get("programs").is_none());
    let session = paths::session_dir(&made.world.env).expect("the folder");
    made.nowhere(&session, &made.secrets());
    let socket = std::fs::metadata(made.socket()).expect("the socket");
    assert!(socket.file_type().is_socket());
    assert_eq!(socket.permissions().mode() & 0o777, 0o600);
    let folder = paths::socket_dir(&made.world.env).expect("the folder");
    let folder = std::fs::metadata(folder).expect("the folder");
    assert_eq!(folder.permissions().mode() & 0o777, 0o700);
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_log_names_the_reviewer_of_web1_and_says_why_review_is_off_on_web2() {
    let made = plain();
    let run = made.begin(&[("ssh", &["web1", "web2", "web3"])]).await;
    let err = run.err.text();
    assert!(has_row(&err, "ssh REVIEW web1 reviewer r1, accepts sure"), "{err}");
    assert!(
        has_row(&err, "ssh WARN web2 review is off: TEST_MISSING_KEY is not set"),
        "{err}"
    );
    let of_web3 = |row: &String| row.starts_with("ssh REVIEW web3") || row.starts_with("ssh WARN web3");
    assert!(!rows(&err).iter().any(of_web3), "{err}");
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unlisted_command_is_approved_by_the_model_which_gets_the_key_and_only_what_it_judges() {
    let made = plain();
    let run = made.begin(&[("ssh", &["web1", "web2", "web3"])]).await;
    let (failed, text) = made.ssh("web1", "df -h").await;
    assert!(!failed, "{text}");
    assert!(text.contains("df -h"), "{text}");
    assert_eq!(made.provider.count(), 1);
    let subject = json!({"policy": POLICY, "target": {"kind": "ssh", "name": "web1"}, "command": ["df", "-h"]});
    let (path, authorization, model, asked) = made.provider.request(0);
    assert_eq!(
        (path.as_str(), authorization, model.as_str(), asked),
        (
            "/v1/chat/completions",
            Some(format!("Bearer {KEY}")),
            "test-model",
            subject
        )
    );
    until("the call line", || {
        rows(&run.out.text())
            .iter()
            .any(|row| row.contains("ssh web1 ok") && row.contains("df -h"))
    })
    .await;
    let (out, err) = stop(run).await;
    assert!(!out.contains(KEY) && !err.contains(KEY));
    made.nowhere(&made.world.folder.at("s"), &made.secrets());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unlisted_command_on_a_target_whose_key_is_missing_is_refused_without_the_model() {
    let made = plain();
    let run = made.begin(&[("ssh", &["web1", "web2", "web3"])]).await;
    let (failed, text) = made.ssh("web2", "df -h").await;
    assert!(failed, "{text}");
    assert!(text.starts_with("REFUSED (ssh web2)"), "{text}");
    assert!(!text.contains("reviewer"), "{text}");
    assert_eq!(made.provider.count(), 0);
    let (failed, text) = made.ssh("web2", "uptime").await;
    assert!(!failed, "{text}");
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn after_the_stop_the_socket_is_gone_and_asking_it_answers_review_not_available() {
    let made = plain();
    let run = made.begin(&[("ssh", &["web1"])]).await;
    assert!(made.socket_there());
    stop(run).await;
    assert!(!made.socket_there());
    assert_eq!(made.asked_after().await.as_deref(), Some(NOT_AVAILABLE));
}

#[tokio::test(flavor = "multi_thread")]
async fn no_socket_is_made_when_no_opened_target_has_review() {
    for names in [&["web3"][..], &["web2", "web3"]] {
        let made = plain();
        let run = made.begin(&[("ssh", names)]).await;
        let folder = paths::socket_dir(&made.world.env).expect("the folder");
        let review = std::fs::read_dir(folder)
            .expect("the folder")
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().starts_with("review"));
        assert!(!review, "{names:?}");
        assert!(!run.err.text().contains("REVIEW"), "{names:?}");
        stop(run).await;
    }
    let missing = "/tmp/ks-sp-no-such-folder-here";
    let repo = json!({"name": "repo", "cwd": missing, "description": "a repo", "allow": ["cat *"],
        "review": {"reviewer": "r1", "policy": POLICY, "programs": ["ls"]}});
    let made = made(json!({"ssh": three(), "local": [repo]}), &[], json!({}));
    let run = made.begin(&[("ssh", &["web3"]), ("local", &["repo"])]).await;
    let err = run.err.text();
    let row = format!("loc SKIPPED repo a repo folder not found: {missing}");
    assert!(has_row(&err, &row), "{err}");
    assert!(!made.socket_there());
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_review_service_that_cannot_start_turns_review_off_with_a_warning() {
    let made = plain();
    let run = made
        .begin_with(&[("ssh", &["web1", "web3"])], |host| {
            host.hooks.fail_review = Some("no socket for you".into());
        })
        .await;
    let err = run.err.text();
    assert!(
        has_row(&err, "ssh WARN web1 review is off: could not start the review service"),
        "{err}"
    );
    assert!(!rows(&err).iter().any(|row| row.starts_with("ssh REVIEW")), "{err}");
    until("READY", || {
        rows(&run.out.text()).iter().any(|row| row.contains("READY 2 targets"))
    })
    .await;
    for target in made.targets() {
        assert!(target.get("review").is_none(), "{target}");
    }
    let (failed, text) = made.ssh("web1", "df -h").await;
    assert!(failed, "{text}");
    assert_eq!(made.provider.count(), 0);
    stop(run).await;
}

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a port");
    listener.local_addr().expect("a port").port()
}

#[tokio::test(flavor = "multi_thread")]
async fn no_child_of_the_session_gets_the_key() {
    let lab = json!({"name": "lab", "proxyPort": free_port(), "description": "lab cluster", "allow": ["get ..."],
        "review": {"reviewer": "r1", "policy": POLICY}});
    let mut made = made(json!({"ssh": three(), "kubernetes": [lab]}), &[], json!({}));
    let kubeconfig = made.world.folder.at("kube.yaml");
    std::fs::write(&kubeconfig, "apiVersion: v1\n").expect("a kubeconfig");
    let file = made.world.folder.at("c/inventory.json");
    let mut inventory = js::parse(&std::fs::read_to_string(&file).expect("there")).expect("JSON");
    inventory["kubernetes"][0]["kubeconfig"] = kubeconfig.into();
    std::fs::write(&file, js::stringify(&inventory)).expect("written");
    let mut env = made.world.env.clone();
    kubectl::with_kubectl(&made.world.folder, &mut env);
    // Each program writes the variables it got before it does its work.
    let (ssh_log, kube_log) = (
        made.world.folder.at("ssh-env.log"),
        made.world.folder.at("kube-env.log"),
    );
    for (name, log) in [("KSPROXY_SSH", &ssh_log), ("KSPROXY_KUBECTL", &kube_log)] {
        let inner = env[name].clone();
        let script = format!("#!/bin/sh\nenv >> '{log}'\nexec '{inner}' \"$@\"\n");
        let program = made.world.folder.script(&format!("told-{name}"), &script);
        env.insert(name.into(), program);
    }
    made.world.env = env;
    let run = made.begin(&[("ssh", &["web1"]), ("kubernetes", &["lab"])]).await;
    let reviews: Vec<(String, Option<Value>)> = made
        .targets()
        .iter()
        .map(|t| (js::to_text(&t["name"]), t.get("review").cloned()))
        .collect();
    let on = |name: &str| (name.to_owned(), Some(Value::from(true)));
    assert_eq!(reviews, [on("web1"), on("lab")], "{}", run.err.text());
    let err = run.err.text();
    assert!(has_row(&err, "kube REVIEW lab reviewer r1, accepts sure"), "{err}");
    let (failed, text) = made.ssh("web1", "env").await;
    assert!(!failed, "{text}");
    assert_eq!(made.provider.count(), 1);
    stop(run).await;

    let calls = made.world.folder.read("ssh.log");
    assert!(calls.contains("-M|"), "the master was started: {calls}");
    assert!(calls.contains("|-O|exit|"), "the master was closed: {calls}");
    assert!(
        calls.contains("ran env") || calls.contains("|env|"),
        "the command ran: {calls}"
    );
    for log in [&ssh_log, &kube_log] {
        let seen = std::fs::read_to_string(log).expect("the program ran");
        assert!(seen.contains("KSPROXY_"), "{log}");
        assert!(!seen.contains("TEST_REVIEW_KEY"), "{log}");
        assert!(!seen.contains(KEY), "{log}");
    }
    assert!(!calls.contains(KEY));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reviewed_local_target_records_its_programs_and_its_command_never_gets_the_key() {
    let repo = json!({"name": "repo", "description": "a repo", "allow": ["cat *"],
        "review": {"reviewer": "r1", "policy": POLICY, "programs": ["ls", "env"]}});
    let made = made(json!({"local": [repo]}), &[], json!({}));
    let run = made.begin(&[("local", &["repo"])]).await;
    let target = made.targets()[0].clone();
    assert_eq!(target["review"], json!(true));
    assert_eq!(target["programs"], json!(["ls", "env"]));
    let err = run.err.text();
    assert!(has_row(&err, "loc REVIEW repo reviewer r1, accepts sure"), "{err}");
    let session = paths::session_dir(&made.world.env).expect("the folder");
    made.nowhere(&session, &made.secrets());
    assert!(std::fs::metadata(&made.project).is_ok());

    let exec = async |command: &str| {
        let (failed, text) = made
            .exec("local_exec", json!({"target": "repo", "command": command}))
            .await;
        assert!(!failed, "{text}");
        text
    };
    let listed = exec("ls -a").await;
    assert!(listed.contains("a.txt"), "{listed}");
    let subject = json!({"policy": POLICY, "target": {"kind": "local", "name": "repo"}, "command": ["ls", "-a"]});
    assert_eq!(made.provider.request(0).3, subject);
    let env = exec("env").await;
    assert!(env.contains("PATH="), "{env}");
    assert!(!env.contains("TEST_REVIEW_KEY") && !env.contains(KEY), "{env}");
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reviewer_without_a_key_name_is_asked_without_an_authorization_header() {
    let mut web4 = ssh_target("web4", Some("r3"));
    web4["review"]["accept"] = json!(["sure", "likely"]);
    let made = made(json!({"ssh": [web4]}), &[], json!({}));
    let run = made.begin(&[("ssh", &["web4"])]).await;
    let err = run.err.text();
    assert!(
        has_row(&err, "ssh REVIEW web4 reviewer r3, accepts sure and likely"),
        "{err}"
    );
    let (failed, text) = made.ssh("web4", "df -h").await;
    assert!(!failed, "{text}");
    assert_eq!(made.provider.count(), 1);
    assert_eq!(made.provider.request(0).1, None);
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_empty_key_variable_counts_as_not_set() {
    let made = made(json!({"ssh": three()}), &[("TEST_REVIEW_KEY", "")], json!({}));
    let run = made.begin(&[("ssh", &["web1"])]).await;
    let err = run.err.text();
    assert!(
        has_row(&err, "ssh WARN web1 review is off: TEST_REVIEW_KEY is not set"),
        "{err}"
    );
    assert!(!made.socket_there());
    assert!(made.targets()[0].get("review").is_none());
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn every_way_of_stopping_closes_the_review_service_and_removes_the_socket() {
    for signal in [Signal::Interrupt, Signal::Terminate, Signal::HangUp] {
        let made = plain();
        let run = made.begin(&[("ssh", &["web1"])]).await;
        assert!(made.socket_there(), "{signal:?}");
        run.signals.send(signal);
        let (code, _, err) = run.ended().await;
        assert_eq!(code, Ok(0), "{signal:?}: {err}");
        assert!(!made.socket_there(), "{signal:?}");
        assert_eq!(made.asked_after().await.as_deref(), Some(NOT_AVAILABLE), "{signal:?}");
    }
    // The output that is closed: the next line of a call cannot be written.
    let made = plain();
    let term = term::launch(&made.world.env, only(&[("ssh", &["web1"])]), term::plain(), |_, _| {});
    term.shows("Ctrl-C closes every connection.").await;
    assert!(made.socket_there());
    term.out.closed.store(true, Ordering::SeqCst);
    made.ssh("web1", "uptime").await;
    term.ended().await.0.expect("an exit code");
    assert!(!made.socket_there());
    assert_eq!(made.asked_after().await.as_deref(), Some(NOT_AVAILABLE));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_does_not_wait_for_a_model_call_in_flight_and_that_call_is_cut_off() {
    let made = Arc::new(made(json!({"ssh": three()}), &[], json!({"timeoutSeconds": 60})));
    made.provider.model.hold.store(true, Ordering::SeqCst);
    let run = made.begin(&[("ssh", &["web1"])]).await;
    let asking = {
        let made = made.clone();
        tokio::spawn(async move { made.ssh("web1", "df -h").await })
    };
    until("the model call", || made.provider.count() == 1).await;
    let from = Instant::now();
    stop(run).await;
    assert!(from.elapsed() < Duration::from_secs(30), "{:?}", from.elapsed());
    let (failed, text) = asking.await.expect("the call");
    assert!(failed, "{text}");
    assert!(
        text.starts_with("REFUSED (ssh web1): ") && text.ends_with("The reviewer did not approve it."),
        "{text}"
    );
    until("the model call to be cut off", || {
        made.provider.model.stopped.load(Ordering::SeqCst)
    })
    .await;
    // The stop, the answer of the call and the cut all came well before the time limit of the model call, 60 s here.
    assert!(from.elapsed() < Duration::from_secs(30), "{:?}", from.elapsed());
    assert!(!made.socket_there());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stale_review_socket_is_sent_no_exit_and_does_not_stop_the_next_start() {
    let made = plain();
    let folder = paths::socket_dir(&made.world.env).expect("the folder");
    paths::ensure_dir(&folder).expect("the folder");
    std::fs::write(made.socket(), "left over").expect("written");
    let run = made.begin(&[("ssh", &["web1"])]).await;
    assert!(
        std::fs::metadata(made.socket())
            .expect("the socket")
            .file_type()
            .is_socket()
    );
    let calls = made.world.folder.read("ssh.log");
    assert!(!calls.contains(&made.socket()), "{calls}");
    let (failed, text) = made.ssh("web1", "df -h").await;
    assert!(!failed, "{text}");
    stop(run).await;
    assert!(!made.socket_there());
}
