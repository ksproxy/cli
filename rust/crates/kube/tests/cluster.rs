//! A cluster that is open: its tunnel, its proxy, the checks through it and what is left behind. The kubectl is a
//! stand-in (common/fake-kubectl.sh), the ssh connections too.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

#[path = "common/ports.rs"]
mod ports;

use ksp_base::stand_ins::{StandInFiles, StandInSsh};
use ksp_base::traits::{
    AskLogin, Askpass, Boxed, CheckCtx, Kind, Master, MasterOpen, OpenCtx, OpenFailed, Opened, SecretFiles,
    SshConnections,
};
use ksp_base::{Env, Object, js, session, started};
use ksp_kube::KubeKind;
use ksp_kube::cluster::{self, ClusterHandle, OpenCluster, Opening};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::watch;

// --- The stand-in kubectl ---

fn set(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn append(file: &str, line: &str) {
    let mut file = fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(file)
        .expect("a log");
    writeln!(file, "{line}").expect("a line");
}

/// Not a test: the program that `common/fake-kubectl.sh` runs. Without its variable it does nothing.
#[test]
fn fake_kubectl() {
    if set("KSP_EXE").is_none() {
        return;
    }
    let args: Vec<String> = std::env::args().skip_while(|a| a != "--").skip(1).collect();
    if let Some(file) = set("KSP_FAKE_ARGS") {
        append(&file, &args.join(" "));
    }
    let port: u16 = args
        .iter()
        .find_map(|a| a.strip_prefix("--port="))
        .and_then(|p| p.parse().ok())
        .expect("a port");
    let status = set("KSP_FAKE_STATUS").unwrap_or_else(|| "200".into());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime");
    runtime.block_on(async move {
        use tokio::signal::unix::{SignalKind, signal};
        let signals = set("KSP_FAKE_SIGNALS");
        let ignore_term = set("KSP_FAKE_IGNORE_TERM").is_some();
        let mut term = signal(SignalKind::terminate()).expect("a handler");
        let mut int = signal(SignalKind::interrupt()).expect("a handler");
        if let Some(file) = set("KSP_FAKE_BROWSER") {
            let mut sleep = program("sleep");
            sleep.arg("600").stdout(Stdio::null());
            let mut browser = started::spawn_alone(|| sleep.spawn()).expect("sleep");
            append(&file, &browser.id().to_string());
            std::thread::spawn(move || browser.wait());
        }
        let listener = match set("KSP_FAKE_NO_LISTEN") {
            Some(_) => None,
            None => Some(tokio::net::TcpListener::bind(("127.0.0.1", port)).await.expect("the port")),
        };
        if let Some(file) = &signals {
            append(file, "started");
        }
        let serve = async {
            let Some(listener) = listener else {
                return std::future::pending().await;
            };
            loop {
                let (mut socket, _) = listener.accept().await.expect("a connection");
                if set("KSP_FAKE_HOLD").is_some() {
                    append(&set("KSP_FAKE_HOLD").unwrap_or_default(), "held");
                    std::mem::forget(socket);
                    continue;
                }
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                let mut request = [0; 1024];
                let _ = socket.read(&mut request).await;
                let body = set("KSP_FAKE_BODY")
                    .unwrap_or_else(|| r#"{"major":"1","minor":"31","gitVersion":"v1.31.2"}"#.into());
                let answer = format!(
                    "HTTP/1.1 {status} x\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(answer.as_bytes()).await;
            }
        };
        let signalled = async {
            loop {
                tokio::select! {
                    _ = term.recv() => {
                        if let Some(file) = &signals {
                            append(file, "SIGTERM");
                        }
                        if !ignore_term {
                            return;
                        }
                    }
                    _ = int.recv() => {
                        if let Some(file) = &signals {
                            append(file, "SIGINT");
                        }
                        return;
                    }
                }
            }
        };
        // It never stays for good, also when a test fails.
        tokio::select! {
            () = serve => {}
            () = signalled => {}
            () = tokio::time::sleep(Duration::from_secs(600)) => {}
        }
    });
    ksp_base::started::exit(0);
}

fn program(name: &str) -> Command {
    let env = Env::from_iter([("PATH".to_owned(), "/usr/bin:/bin".to_owned())]);
    ksp_base::exec::command(name, &env)
}

// --- The world of one test ---

struct World {
    dir: String,
    env: Env,
}

impl World {
    fn new() -> World {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let tmp = fs::canonicalize("/tmp").expect("/tmp");
        let dir = format!(
            "{}/kc-{}-{}",
            tmp.display(),
            tmp_names::tag(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        );
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("a folder");
        fs::write(format!("{dir}/kc.yaml"), "x").expect("a kubeconfig");
        let exe = std::env::current_exe().expect("this program");
        let env = [
            ("PATH", "/usr/bin:/bin".to_owned()),
            ("KSPROXY_STATE_DIR", dir.clone()),
            (
                "KSPROXY_KUBECTL",
                concat!(env!("CARGO_MANIFEST_DIR"), "/tests/common/fake-kubectl.sh").to_owned(),
            ),
            ("KSP_EXE", exe.display().to_string()),
            ("LLVM_PROFILE_FILE", "/dev/null".to_owned()),
        ]
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect();
        World { dir, env }
    }

    fn with(mut self, name: &str, value: &str) -> World {
        self.env.insert(name.to_owned(), value.to_owned());
        self
    }

    fn at(&self, name: &str) -> String {
        format!("{}/{name}", self.dir)
    }

    fn lines(&self, name: &str) -> Vec<String> {
        let text = fs::read_to_string(self.at(name)).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }

    fn target(&self, port: u16) -> Object {
        object(json!({
            "kind": "kubernetes", "name": "lab", "kubeconfig": self.at("kc.yaml"), "proxyPort": port,
            "tunnel": null, "manifestRoots": [], "description": "", "allow": ["get ..."],
        }))
    }

    fn tunnelled(&self, port: u16, local: u16) -> Object {
        let mut target = self.target(port);
        target.insert(
            "tunnel".into(),
            json!({ "host": "jump", "localPort": local, "remote": "127.0.0.1:6443" }),
        );
        target
    }
}

impl Drop for World {
    fn drop(&mut self) {
        for pid in self.lines("browsers") {
            if let Ok(pid) = pid.parse() {
                session::signal(pid, libc::SIGKILL).ok();
            }
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn object(value: Value) -> Object {
    value.as_object().cloned().expect("an object")
}

/// A port that nothing listens on, given to one test once. It is found by a connect: a listener made to look would be
/// held for a moment by a program that another test starts, and the port would seem taken.
fn free_port() -> u16 {
    ports::free_port(21_000)
}

async fn until(check: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < end, "not within 20 s");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

// A program that is started while a test has a listener of a look at a port, such as that of `port_held`, holds it
// until its exec, and the port seems taken. So each start of a program of these tests is made alone.
fn spawn(command: &mut Command) -> std::io::Result<std::process::Child> {
    started::spawn_alone(|| command.spawn())
}

/// `Command::output`, which holds the lock of the starts for the start alone.
fn output(command: &mut Command) -> std::io::Result<std::process::Output> {
    let child = spawn(
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped()),
    )?;
    child.wait_with_output()
}

/// Whether the process runs: one that ended and is not waited for yet does not.
fn runs(pid: i32) -> bool {
    let command = output(program("ps").args(["-o", "stat=", "-p", &pid.to_string()])).expect("ps");
    let state = String::from_utf8_lossy(&command.stdout);
    !js::trim(&state).is_empty() && !js::trim(&state).starts_with('Z')
}

fn group_of(pid: i32) -> String {
    let command = output(program("ps").args(["-o", "pgid=", "-p", &pid.to_string()])).expect("ps");
    js::trim(&String::from_utf8_lossy(&command.stdout)).to_owned()
}

fn opening<'a>(world: &'a World, target: &'a Object, ssh: Arc<dyn SshConnections>) -> Opening<'a> {
    Opening {
        target,
        session_dir: &world.dir,
        ssh,
        stop: None,
        batch: false,
        group: false,
        screen_stop: None,
        run_stop: None,
        password: None,
        hide: Arc::new(str::to_owned),
    }
}

async fn open(world: &World, target: &Object) -> Result<OpenCluster, OpenFailed> {
    cluster::open_cluster(opening(world, target, Arc::new(StandInSsh::default())), &world.env).await
}

fn error_of(result: Result<OpenCluster, OpenFailed>) -> String {
    result.map(drop).expect_err("a failure").error
}

async fn close(handle: &ClusterHandle) {
    handle
        .close(Duration::from_millis(5000), Duration::from_millis(5000))
        .await;
}

/// Whether nothing listens there, soon: a program that another test starts can hold a listener for a moment more.
async fn free(port: u16) -> bool {
    let end = Instant::now() + Duration::from_secs(10);
    while cluster::port_listening(port, Duration::from_millis(500)).await {
        if Instant::now() >= end {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    true
}

// --- test/kube.test.js ---

#[tokio::test]
async fn a_cluster_opens_with_its_proxy_and_closes() {
    let world = World::new();
    let port = free_port();
    let target = world.target(port);
    let opened = open(&world, &target).await.expect("open").handle;
    assert_eq!((opened.state.as_str(), &opened.tunnel), ("up", &Value::Null));
    assert!(fs::metadata(world.at("kube-lab.log")).is_ok());
    assert_eq!(cluster::probe_version(port, Duration::from_secs(4)).await, "up");
    let pid = opened.pid().expect("a pid");
    // Without `group` it runs in the group of ksproxy, with its terminal.
    assert_eq!(group_of(pid), group_of(std::process::id().cast_signed()));
    let record = fs::read_to_string(world.at("s/kube-lab.pid")).expect("the record");
    assert!(
        record.starts_with(&format!("{{\"pid\":{pid},\"startedAt\":")),
        "{record}"
    );
    assert!(record.ends_with(",\"program\":\"fake-kubectl.sh\"}\n"), "{record}");
    close(&opened).await;
    assert!(!runs(pid));
    assert!(fs::metadata(world.at("s/kube-lab.pid")).is_err());
    assert!(free(port).await);
}

#[tokio::test]
async fn an_answer_401_is_auth_and_500_is_fail() {
    for (status, state) in [("401", "auth"), ("403", "auth"), ("500", "fail")] {
        let world = World::new().with("KSP_FAKE_STATUS", status);
        let target = world.target(free_port());
        let opened = open(&world, &target).await.expect("open").handle;
        assert_eq!(opened.state, state, "{status}");
        close(&opened).await;
    }
}

#[tokio::test]
async fn a_missing_kubeconfig_and_a_port_in_use_fail_before_anything_runs() {
    let world = World::new().with("KSP_FAKE_ARGS", "/nowhere");
    let mut target = world.target(free_port());
    target.insert("kubeconfig".into(), world.at("nope.yaml").into());
    let hidden = cluster::Opening {
        hide: Arc::new(|text: &str| text.replace("nope", "[x]")),
        ..opening(&world, &target, Arc::new(StandInSsh::default()))
    };
    let error = error_of(cluster::open_cluster(hidden, &world.env).await);
    assert_eq!(error, format!("kubeconfig not found: {}", world.at("[x].yaml")));

    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a port");
    let port = listener.local_addr().expect("an address").port();
    let target = world.target(port);
    assert_eq!(
        error_of(open(&world, &target).await),
        format!("port {port} is already in use")
    );
    assert!(cluster::port_held(port));
    assert!(cluster::port_listening(port, Duration::from_millis(500)).await);
    drop(listener);
    // A program that another test starts right now can hold the listener for a moment more.
    let end = Instant::now() + Duration::from_secs(10);
    while cluster::port_held(port) {
        assert!(Instant::now() < end, "the port stays held");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(free(port).await);
}

/// The ssh connections of a test: what was asked, and what an open gives.
#[derive(Default)]
struct Ssh {
    done: Mutex<Vec<String>>,
    fails: bool,
}

impl SshConnections for Ssh {
    fn open_master<'a>(&'a self, open: MasterOpen<'a>, _: &'a Env) -> Boxed<'a, Result<Master, OpenFailed>> {
        let what = format!(
            "open {} {} {} batch={} login={} stop={}",
            open.host,
            open.socket,
            open.extra.join(" "),
            open.batch,
            open.login.is_some(),
            open.stop.is_some(),
        );
        self.done.lock().unwrap().push(what);
        let result = if self.fails {
            Err(OpenFailed {
                error: "ssh exited with code 255".into(),
                gave_secret: Some("P".into()),
                late: false,
            })
        } else {
            Ok(Master {
                pid: Some(4242),
                unused_secrets: Vec::new(),
            })
        };
        Box::pin(std::future::ready(result))
    }
    fn close_master<'a>(&'a self, socket: &'a str, host: &'a str, pid: Option<i32>, _: &'a Env) -> Boxed<'a, ()> {
        self.done.lock().unwrap().push(format!("close {host} {socket} {pid:?}"));
        Box::pin(std::future::ready(()))
    }
    fn check_master<'a>(&'a self, _: &'a str, _: &'a str, _: &'a Env) -> Boxed<'a, bool> {
        Box::pin(std::future::ready(true))
    }
}

#[tokio::test]
async fn the_tunnel_is_opened_first_and_closed_after_the_proxy() {
    let world = World::new();
    let ssh = Arc::new(Ssh::default());
    let target = world.tunnelled(free_port(), 16443);
    let opened = cluster::open_cluster(opening(&world, &target, ssh.clone()), &world.env)
        .await
        .expect("open")
        .handle;
    let socket = world.at("s/tun-lab");
    assert_eq!(opened.tunnel, json!({ "host": "jump", "socket": socket, "pid": 4242 }));
    close(&opened).await;
    // A second close does nothing.
    close(&opened).await;
    drop(opened);
    let done = ssh.done.lock().unwrap().clone();
    assert_eq!(
        done,
        [
            format!("open jump {socket} -L 127.0.0.1:16443:127.0.0.1:6443 batch=false login=false stop=false"),
            format!("close jump {socket} Some(4242)"),
        ]
    );
}

#[tokio::test]
async fn a_tunnel_that_does_not_open_is_said_with_the_secret_it_got() {
    let world = World::new().with("KSP_FAKE_ARGS", "/nowhere");
    let ssh = Arc::new(Ssh {
        fails: true,
        ..Ssh::default()
    });
    let target = world.tunnelled(free_port(), 16443);
    let failed = cluster::open_cluster(opening(&world, &target, ssh), &world.env).await;
    let failed = failed.map(drop).expect_err("a failure");
    assert_eq!(failed.error, "ssh tunnel: ssh exited with code 255");
    assert_eq!(failed.gave_secret.as_deref(), Some("P"));
}

// --- test/kube-extra.test.js ---

#[tokio::test]
async fn a_kubectl_that_cannot_be_started_and_a_log_that_cannot_be_made_are_said() {
    let world = World::new();
    let missing = world.at("no-kubectl");
    let world = world.with("KSPROXY_KUBECTL", &missing);
    let ssh = Arc::new(Ssh::default());
    let target = world.tunnelled(free_port(), 16443);
    let failed = cluster::open_cluster(opening(&world, &target, ssh.clone()), &world.env).await;
    assert_eq!(error_of(failed), "kubectl proxy did not start; see kube-lab.log");
    assert!(
        ssh.done.lock().unwrap().last().unwrap().starts_with("close jump"),
        "the tunnel is closed again"
    );

    let target = world.target(free_port());
    let missing = world.at("missing-session-dir");
    let elsewhere = Opening {
        session_dir: &missing,
        ..opening(&world, &target, Arc::new(StandInSsh::default()))
    };
    let error = error_of(cluster::open_cluster(elsewhere, &world.env).await);
    assert!(error.starts_with("ENOENT"), "{error}");
}

#[tokio::test]
async fn a_proxy_that_never_answers_probes_as_fail_and_a_closed_port_too() {
    // A listener that takes the connection and says nothing.
    // A port that no other test gets, so that nothing answers there after the listener is gone.
    let port = free_port();
    let listener = TcpListener::bind(("127.0.0.1", port)).expect("a port");
    assert_eq!(cluster::probe_version(port, Duration::from_millis(100)).await, "fail");
    drop(listener);
    assert_eq!(cluster::probe_version(port, Duration::from_secs(4)).await, "fail");
}

/// A program that runs until it is killed, or says so once it ignores SIGTERM.
fn helper(script: &str, args: &[&str]) -> std::process::Child {
    let mut command = program("sh");
    command
        .args(["-c", script, "sh"])
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    command.process_group(0);
    let mut child = spawn(&mut command).expect("sh");
    let mut ready = [0; 1];
    child
        .stdout
        .as_mut()
        .expect("a pipe")
        .read_exact(&mut ready)
        .expect("ready");
    child
}

#[tokio::test]
async fn a_proxy_that_ignores_sigterm_gets_sigkill() {
    let world = World::new()
        .with("KSP_FAKE_IGNORE_TERM", "1")
        .with("KSP_FAKE_SIGNALS", "/dev/null");
    let target = world.target(free_port());
    let opened = open(&world, &target).await.expect("open").handle;
    let pid = opened.pid().expect("a pid");
    opened.close(Duration::from_millis(150), Duration::from_secs(5)).await;
    assert!(!runs(pid));
}

/// The record of a program, as a start that was killed leaves it.
fn record(world: &World, name: &str, pid: i32, extra: Value) -> String {
    let file = world.at(name);
    let mut record = object(json!({ "pid": pid, "startedAt": session::process_start_time(pid) }));
    record.extend(object(extra));
    fs::write(&file, js::stringify(&record.into())).expect("a record");
    file
}

const STAYS: &str = "echo; while :; do sleep 1; done";
const STUBBORN: &str = "trap '' TERM; echo; while :; do sleep 1; done";

/// The signals a cleanup sent, and those a test lets through.
type Sent = Arc<Mutex<Vec<(i32, i32)>>>;

fn signals(pass: impl Fn(i32, i32) -> bool + Send + Sync + 'static) -> (cluster::Kill, Sent) {
    let sent = Arc::new(Mutex::new(Vec::new()));
    let log = sent.clone();
    let kill: cluster::Kill = Arc::new(move |pid, number| {
        if number != 0 {
            log.lock().unwrap().push((pid, number));
            if !pass(pid, number) {
                return Ok(());
            }
        }
        // A helper leads its group, so a signal to the group reaches it.
        if pid < 0 {
            session::signal_group(-pid, number)
        } else {
            session::signal(pid, number)
        }
    });
    (kill, sent)
}

async fn reap(world: &World, kill: Option<cluster::Kill>, ms: u64) -> usize {
    cluster::reap_stale_proxies(&world.dir, kill, Duration::from_millis(ms)).await
}

fn pid_of(child: &std::process::Child) -> i32 {
    child.id().cast_signed()
}

fn end(mut child: std::process::Child) {
    session::end_group(pid_of(&child)).ok();
    child.wait().expect("ended");
}

#[tokio::test]
async fn a_proxy_that_cannot_be_signalled_stays_and_its_record_goes() {
    let world = World::new();
    let child = helper(STAYS, &["proxy", "x"]);
    let file = record(&world, "kube-a.pid", pid_of(&child), json!({}));
    let kill: cluster::Kill = Arc::new(|pid, number| {
        if number == libc::SIGTERM {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
        session::signal(pid, number)
    });
    assert_eq!(reap(&world, Some(kill), 100).await, 0);
    assert!(runs(pid_of(&child)));
    assert!(fs::metadata(file).is_err());
    end(child);
}

#[tokio::test]
async fn a_stale_proxy_gets_sigterm_and_then_sigkill_alone_or_with_its_group() {
    for group in [false, true] {
        let world = World::new();
        let child = helper(STUBBORN, &["proxy", "x"]);
        let pid = pid_of(&child);
        let file = record(
            &world,
            "kube-a.pid",
            pid,
            if group { json!({ "group": true }) } else { json!({}) },
        );
        let (kill, sent) = signals(|_, _| true);
        assert_eq!(reap(&world, Some(kill), 100).await, 1);
        let last = if group { -pid } else { pid };
        assert_eq!(*sent.lock().unwrap(), [(pid, libc::SIGTERM), (last, libc::SIGKILL)]);
        until(|| !runs(pid)).await;
        assert!(fs::metadata(file).is_err());
        end(child);
    }
}

#[tokio::test]
async fn a_sigkill_that_fails_is_passed_over() {
    let world = World::new();
    let child = helper(STUBBORN, &["proxy", "x"]);
    let file = record(&world, "kube-a.pid", pid_of(&child), json!({}));
    let kill: cluster::Kill = Arc::new(|pid, number| match number {
        libc::SIGTERM => Ok(()),
        libc::SIGKILL => Err(std::io::ErrorKind::NotFound.into()),
        _ => session::signal(pid, number),
    });
    assert_eq!(reap(&world, Some(kill), 50).await, 1);
    assert!(runs(pid_of(&child)));
    assert!(fs::metadata(file).is_err());
    end(child);
}

#[tokio::test]
async fn only_the_same_process_that_is_a_proxy_is_signalled() {
    let world = World::new();
    let other = helper(STAYS, &["serve"]);
    let proxy = helper(STAYS, &["proxy", "x"]);
    record(&world, "kube-other.pid", pid_of(&other), json!({ "program": 42 }));
    record(&world, "kube-old.pid", pid_of(&proxy), json!({ "startedAt": 1000 }));
    fs::write(world.at("kube-bad.pid"), "{").expect("a record");
    fs::write(world.at("kube-half.pid"), "{\"pid\":1.5,\"startedAt\":1}").expect("a record");
    fs::write(world.at("kube-gone.pid"), "{\"pid\":999999999,\"startedAt\":1}").expect("a record");
    fs::create_dir_all(world.at("kube-dir.pid/inner")).expect("a folder");
    let (kill, sent) = signals(|_, _| true);
    assert_eq!(reap(&world, Some(kill), 100).await, 0);
    assert!(sent.lock().unwrap().is_empty());
    assert!(runs(pid_of(&other)) && runs(pid_of(&proxy)));
    assert!(fs::metadata(world.at("kube-dir.pid/inner")).is_ok());
    let left = fs::read_dir(&world.dir).expect("the folder");
    let left = left
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".pid"))
        .count();
    assert_eq!(left, 1, "only the folder");
    end(other);
    end(proxy);
    assert_eq!(
        cluster::reap_stale_proxies(&world.at("nowhere"), None, Duration::ZERO).await,
        0
    );
}

#[tokio::test]
async fn a_program_that_hides_its_arguments_is_stopped_when_its_name_is_the_recorded_one() {
    let world = World::new();
    // Its whole command line is the name it was started by.
    let mut command = program("sleep");
    command.arg0("kubectl").arg("600");
    let hidden = spawn(&mut command).expect("sleep");
    let pid = pid_of(&hidden);
    record(&world, "kube-a.pid", pid, json!({ "program": "kubectl 600" }));
    assert_eq!(reap(&world, None, 2000).await, 1);
    until(|| !runs(pid)).await;
    let mut hidden = hidden;
    hidden.wait().expect("ended");
}

#[tokio::test]
async fn the_kind_says_how_many_proxies_of_an_earlier_run_it_closed() {
    let world = World::new();
    assert!(KubeKind.reap_stale(&world.dir, &world.env).await.is_empty());
    let child = helper(STAYS, &["proxy", "x"]);
    record(&world, "kube-a.pid", pid_of(&child), json!({}));
    let said = KubeKind.reap_stale(&world.dir, &world.env).await;
    assert_eq!(said, ["closed 1 proxy process(es) left by an earlier run"]);
    end(child);
}

// --- test/kube-group.test.js ---

/// A proxy of the screen, with a program that it started, as a login of a kubeconfig opens a browser.
async fn with_browser(world: World, group: bool) -> (World, OpenCluster, i32, i32) {
    let browsers = world.at("browsers");
    let world = world.with("KSP_FAKE_BROWSER", &browsers);
    let target = world.target(free_port());
    let screen = Opening {
        group,
        ..opening(&world, &target, Arc::new(StandInSsh::default()))
    };
    let opened = cluster::open_cluster(screen, &world.env).await.expect("open");
    let pid = opened.handle.pid().expect("a pid");
    until(|| world.lines("browsers").len() == 1).await;
    let browser = world.lines("browsers")[0].parse().expect("a pid");
    (world, opened, pid, browser)
}

#[tokio::test]
async fn a_proxy_of_the_screen_leads_its_own_session_and_sigterm_spares_what_it_started() {
    let (world, opened, pid, browser) = with_browser(World::new(), true).await;
    assert_eq!(group_of(pid), pid.to_string());
    assert_eq!(group_of(browser), pid.to_string());
    assert!(
        fs::read_to_string(world.at("s/kube-lab.pid"))
            .unwrap()
            .contains("\"group\":true")
    );
    close(&opened.handle).await;
    assert!(!runs(pid));
    assert!(runs(browser));
}

#[tokio::test]
async fn a_proxy_of_the_screen_that_stays_gets_sigkill_with_its_group_and_one_of_start_alone() {
    for group in [true, false] {
        let world = World::new().with("KSP_FAKE_IGNORE_TERM", "1");
        let (_world, opened, pid, browser) = with_browser(world, group).await;
        opened
            .handle
            .close(Duration::from_millis(100), Duration::from_secs(5))
            .await;
        assert!(!runs(pid));
        if group {
            until(|| !runs(browser)).await;
        } else {
            assert!(runs(browser));
        }
    }
}

#[tokio::test]
async fn the_close_limit_kills_the_proxy_at_once() {
    for group in [true, false] {
        let world = World::new().with("KSP_FAKE_IGNORE_TERM", "1");
        let (_world, opened, pid, browser) = with_browser(world, group).await;
        let at = Opened {
            held: Some(Arc::new(opened.handle)),
            ..Opened::default()
        };
        KubeKind.on_close_timeout(&at);
        until(|| !runs(pid)).await;
        if group {
            until(|| !runs(browser)).await;
        } else {
            assert!(runs(browser));
        }
    }
}

#[tokio::test]
async fn a_stop_of_the_screen_while_the_proxy_starts_sends_sigint_to_its_group_at_once() {
    let world = World::new().with("KSP_FAKE_NO_LISTEN", "1");
    let signals = world.at("signals");
    let world = world.with("KSP_FAKE_SIGNALS", &signals);
    let target = world.target(free_port());
    let (send, stop) = watch::channel(false);
    let screen = Opening {
        group: true,
        screen_stop: Some(stop),
        run_stop: None,
        ..opening(&world, &target, Arc::new(StandInSsh::default()))
    };
    let env = world.env.clone();
    let started = Instant::now();
    let (opened, ()) = tokio::join!(cluster::open_cluster(screen, &env), async {
        until(|| world.lines("signals") == ["started"]).await;
        send.send_replace(true);
    });
    assert_eq!(error_of(opened), "kubectl proxy did not start; see kube-lab.log");
    assert_eq!(world.lines("signals"), ["started", "SIGINT"]);
    // Far below the 10 s that a start may take.
    assert!(started.elapsed() < Duration::from_secs(9));
}

// --- What a future or a handle that is dropped leaves behind ---

#[tokio::test]
async fn dropping_the_handle_or_the_open_ends_the_proxy_and_the_tunnel() {
    let world = World::new();
    let ssh = Arc::new(Ssh::default());
    let target = world.tunnelled(free_port(), 16443);
    let opened = cluster::open_cluster(opening(&world, &target, ssh.clone()), &world.env)
        .await
        .expect("open");
    let pid = opened.handle.pid().expect("a pid");
    drop(opened);
    assert!(!runs(pid));
    until(|| ssh.done.lock().unwrap().len() == 2).await;
    assert!(fs::metadata(world.at("s/kube-lab.pid")).is_err());

    // Half way: the proxy runs and never listens.
    let world = world.with("KSP_FAKE_NO_LISTEN", "1");
    let target = world.target(free_port());
    let env = world.env.clone();
    let pid_file = world.at("s/kube-lab.pid");
    let pid = tokio::select! {
        _ = cluster::open_cluster(opening(&world, &target, Arc::new(StandInSsh::default())), &env) => panic!("opened"),
        pid = async {
            until(|| fs::read_to_string(&pid_file).is_ok()).await;
            let record = js::parse(&fs::read_to_string(&pid_file).unwrap()).unwrap();
            i32::try_from(record["pid"].as_i64().unwrap()).unwrap()
        } => pid,
    };
    until(|| !runs(pid)).await;
}

// --- open and doctor of the kind ---

fn context<'a>(world: &'a World, secrets: &'a Env, ssh: Arc<dyn SshConnections>) -> OpenCtx<'a> {
    let (_send, stop) = watch::channel(false);
    OpenCtx {
        env: &world.env,
        session_dir: &world.dir,
        secret_files: &[],
        secret_files_problem: None,
        prepared: None,
        secrets,
        stop,
        say: Arc::new(|_, _| {}),
        ssh,
        files: Arc::new(StandInFiles::default()),
        tunnel: None,
        login: None,
        on_refused: None,
        askpass: None,
        missing_secrets: None,
        reconnect: false,
        extra_ca_bundle: None,
        verbose: false,
        in_screen: false,
        checking: false,
    }
}

async fn doctor(opened: &Opened, env: &Env, limit: Duration) -> (bool, String) {
    let (_send, stop) = watch::channel(false);
    let check = KubeKind
        .doctor(CheckCtx {
            env,
            secrets: env,
            time_limit: limit,
            stop,
            opened,
            extra_ca_bundle: None,
        })
        .await;
    (check.ok, check.detail)
}

#[tokio::test]
async fn the_kind_opens_a_target_checks_it_and_closes_it() {
    let world = World::new();
    let port = free_port();
    let target = world.target(port);
    let secrets = Env::new();
    let ctx = OpenCtx {
        secret_files_problem: Some("cannot read another inventory"),
        ..context(&world, &secrets, Arc::new(StandInSsh::default()))
    };
    let opened = KubeKind.open(&target, ctx).await.map_err(|f| f.error).expect("open");
    assert_eq!((opened.warn.as_deref(), opened.notes.len()), (None, 0));
    assert_eq!(opened.extras.get("secretFilesProblem"), Some(&Value::Bool(true)));
    let limit = Duration::from_secs(20);
    assert_eq!(
        doctor(&opened, &world.env, limit).await,
        (true, "server v1.31.2".to_owned())
    );
    KubeKind.close(&opened, &world.env).await;
    assert!(free(port).await);
    assert_eq!(
        doctor(&opened, &world.env, limit).await,
        (false, "the proxy is not answering".to_owned())
    );
}

#[tokio::test]
async fn a_cluster_that_does_not_answer_well_opens_with_a_warning() {
    let world = World::new().with("KSP_FAKE_STATUS", "401");
    let target = world.target(free_port());
    let secrets = Env::new();
    let ctx = context(&world, &secrets, Arc::new(StandInSsh::default()));
    let opened = KubeKind.open(&target, ctx).await.map_err(|f| f.error).expect("open");
    assert_eq!(opened.warn.as_deref(), Some("token rejected by the cluster"));
    let said = doctor(&opened, &world.env, Duration::from_secs(20)).await;
    assert_eq!(
        said,
        (false, "the cluster rejected the credential (HTTP 401)".to_owned())
    );
}

#[tokio::test]
async fn the_check_says_each_kind_of_answer() {
    let rows: [(&str, &str, bool, &str); 5] = [
        ("200", "{}", false, "the cluster gave an answer that is not a version"),
        ("200", "null", false, "the cluster gave an answer that is not a version"),
        (
            "200",
            "no json",
            false,
            "the cluster gave an answer that is not a version",
        ),
        ("200", r#"{"gitVersion":"v1\u0007\u0001x"}"#, true, "server v1 x"),
        ("503", "", false, "the cluster answered HTTP 503"),
    ];
    for (status, body, ok, detail) in rows {
        let world = World::new().with("KSP_FAKE_STATUS", status).with("KSP_FAKE_BODY", body);
        let target = world.target(free_port());
        let opened = open(&world, &target).await.expect("open");
        let at = Opened {
            target,
            held: Some(Arc::new(opened.handle)),
            ..Opened::default()
        };
        let said = doctor(&at, &world.env, Duration::from_secs(20)).await;
        assert_eq!(said, (ok, detail.to_owned()), "{status} {body}");
    }
    // Too long, too late, and stopped.
    let long = format!("{{\"gitVersion\":\"{}\"}}", "v".repeat(70_000));
    let world = World::new().with("KSP_FAKE_BODY", &long);
    let target = world.target(free_port());
    let opened = open(&world, &target).await.expect("open");
    let port = opened.handle.pid().and(target["proxyPort"].as_u64()).expect("a port") as u16;
    let check = cluster::version_check(port, Duration::from_secs(20), None).await;
    assert_eq!(check.detail, "the cluster gave an answer that is too long");
    let silent = TcpListener::bind(("127.0.0.1", 0)).expect("a port");
    let silent_port = silent.local_addr().expect("an address").port();
    let lost = "no answer in time, or the check was stopped";
    let check = cluster::version_check(silent_port, Duration::from_millis(100), None).await;
    assert_eq!(check.detail, lost);
    let (_send, stop) = watch::channel(true);
    let check = cluster::version_check(silent_port, Duration::from_secs(20), Some(stop)).await;
    assert_eq!(check.detail, lost);
    let _ = TcpStream::connect(("127.0.0.1", silent_port));
}

// test/doctor-hooks-core.test.js: what the check asks, the other status of a refused credential, and the cut of a version.
#[tokio::test]
async fn the_check_asks_only_for_the_version_and_cuts_what_it_is_told() {
    let long = format!(r#"{{"major":"1","gitVersion":"v1\n\u001b[31m{}"}}"#, "x".repeat(200));
    let rows = [
        (
            "200 OK",
            long.as_str(),
            (true, format!("server v1 [31m{}…", "x".repeat(64 - "v1 [31m".len() - 1))),
        ),
        (
            "403 Forbidden",
            "no",
            (false, "the cluster rejected the credential (HTTP 403)".to_owned()),
        ),
    ];
    for (status, body, want) in rows {
        let stub = TcpListener::bind(("127.0.0.1", 0)).expect("a port");
        let port = stub.local_addr().expect("an address").port();
        let (status, body) = (status.to_owned(), body.to_owned());
        let served = std::thread::spawn(move || {
            let (mut met, _) = stub.accept().expect("a connection");
            let mut head = Vec::new();
            let mut byte = [0];
            while !head.ends_with(b"\r\n\r\n") && met.read(&mut byte).expect("read") == 1 {
                head.push(byte[0]);
            }
            let length = body.len();
            let answer = format!("HTTP/1.1 {status}\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n{body}");
            met.write_all(answer.as_bytes()).expect("written");
            String::from_utf8_lossy(&head)
                .lines()
                .next()
                .unwrap_or_default()
                .to_owned()
        });
        let check = cluster::version_check(port, Duration::from_secs(20), None).await;
        assert_eq!((check.ok, check.detail), want);
        assert_eq!(served.join().expect("the stub"), "GET /version HTTP/1.1");
    }
}

// --- the lock of the proxy, and the sources of its files and password ---

#[tokio::test]
async fn the_proxy_starts_with_the_paths_that_the_rules_do_not_open() {
    for (allow, block, kept) in [
        (json!(["get secrets"]), json!([]), false),
        (json!(["get secrets"]), json!(["get ..."]), true),
    ] {
        let world = World::new();
        let args = world.at("args");
        let world = world.with("KSP_FAKE_ARGS", &args);
        let port = free_port();
        let mut target = world.target(port);
        target.insert("allow".into(), allow);
        target.insert("block".into(), block);
        let opened = open(&world, &target).await.expect("open").handle;
        let said = world.lines("args");
        let start = format!(
            "--kubeconfig {} proxy --address=127.0.0.1 --port={port} --reject-paths=",
            world.at("kc.yaml")
        );
        let rejected = said[0].strip_prefix(&start).expect("the words of the proxy");
        assert_eq!(rejected.contains("^/api/.*/secrets"), kept);
        close(&opened).await;
    }
}

struct Helper;

impl Askpass for Helper {
    fn login(&self, _: &str, _: &str, _: &str, _: bool) -> Result<Box<dyn AskLogin>, String> {
        Err("not asked here".into())
    }
    fn problem(&self, _: &Object, _: bool) -> Option<String> {
        None
    }
    fn worked(&self, _: &Object) {}
    fn failed(&self, _: &Object) {}
}

#[tokio::test]
async fn a_tunnel_with_a_saved_password_logs_in_through_the_helper_or_opens_with_the_key_alone() {
    let world = World::new();
    let secrets = Env::from_iter([("P".to_owned(), "v".to_owned())]);
    let missing = BTreeMap::from([("P".to_owned(), "secrets P is not set".to_owned())]);
    let tunnel = |key: bool| {
        let mut tunnel =
            json!({ "host": "jump", "localPort": free_port(), "remote": "127.0.0.1:6443", "passwordEnv": "P" });
        if key {
            tunnel["identityFile"] = "/keys/k".into();
        }
        tunnel
    };
    let socket = world.at("s/tun-lab");
    // (reconnect, the value was not found, what ssh gets)
    let rows = [
        (false, false, "batch=false login=true stop=true"),
        (true, false, "batch=false login=true stop=true"),
        (false, true, "batch=true login=false stop=true"),
    ];
    for (reconnect, not_found, got) in rows {
        let ssh = Arc::new(Ssh::default());
        let mut target = world.target(free_port());
        target.insert("tunnel".into(), tunnel(true));
        let ctx = OpenCtx {
            askpass: Some(&Helper),
            reconnect,
            missing_secrets: not_found.then_some(&missing),
            ..context(&world, &secrets, ssh.clone())
        };
        let opened = KubeKind.open(&target, ctx).await.map_err(|f| f.error).expect("open");
        assert!(
            ssh.done.lock().unwrap()[0].ends_with(got),
            "{:?}",
            ssh.done.lock().unwrap()
        );
        assert!(ssh.done.lock().unwrap()[0].starts_with(&format!("open jump {socket} ")));
        KubeKind.close(&opened, &world.env).await;
    }
    // With the key alone, a failure says that the value was not found.
    let ssh = Arc::new(Ssh {
        fails: true,
        ..Ssh::default()
    });
    let mut target = world.target(free_port());
    target.insert("tunnel".into(), tunnel(true));
    let ctx = OpenCtx {
        missing_secrets: Some(&missing),
        ..context(&world, &secrets, ssh)
    };
    let failed = KubeKind.open(&target, ctx).await.map(drop).expect_err("a failure");
    assert_eq!(
        failed.error,
        ksp_base::login_texts::key_alone_text("ssh tunnel: ssh exited with code 255", "secrets P is not set")
    );
    assert_eq!(failed.gave_secret, None);
}

#[tokio::test]
async fn a_password_that_ssh_never_asked_for_is_said_and_a_tunnel_port_in_use_stops_before_ssh() {
    struct Unused;
    impl SshConnections for Unused {
        fn open_master<'a>(&'a self, _: MasterOpen<'a>, _: &'a Env) -> Boxed<'a, Result<Master, OpenFailed>> {
            Box::pin(std::future::ready(Ok(Master {
                pid: None,
                unused_secrets: vec!["P".into()],
            })))
        }
        fn close_master<'a>(&'a self, _: &'a str, _: &'a str, _: Option<i32>, _: &'a Env) -> Boxed<'a, ()> {
            Box::pin(std::future::ready(()))
        }
        fn check_master<'a>(&'a self, _: &'a str, _: &'a str, _: &'a Env) -> Boxed<'a, bool> {
            Box::pin(std::future::ready(true))
        }
    }
    let world = World::new();
    let secrets = Env::new();
    let taken = TcpListener::bind(("127.0.0.1", 0)).expect("a port");
    let taken_port = taken.local_addr().expect("an address").port();
    for (local, fails) in [(free_port(), false), (taken_port, true)] {
        let mut target = world.target(free_port());
        target.insert(
            "tunnel".into(),
            json!({ "host": "jump", "localPort": local, "remote": "127.0.0.1:6443", "passwordEnv": "P" }),
        );
        let ctx = OpenCtx {
            askpass: Some(&Helper),
            ..context(&world, &secrets, Arc::new(Unused))
        };
        match KubeKind.open(&target, ctx).await {
            Ok(opened) => {
                assert!(!fails);
                assert_eq!(opened.notes, [ksp_base::login_texts::not_needed("P")]);
                assert_eq!(opened.unused_secrets, ["P"]);
                KubeKind.close(&opened, &world.env).await;
            }
            Err(failed) => {
                assert!(fails, "{}", failed.error);
                assert_eq!(failed.error, format!("port {local} of its tunnel is already in use"));
            }
        }
    }
}

#[tokio::test]
async fn a_kubeconfig_and_a_key_from_a_source_are_written_first_and_their_paths_are_hidden() {
    let world = World::new();
    let secrets = Env::new();
    let ssh = Arc::new(Ssh::default());
    let mut target = world.target(free_port());
    target.insert("kubeconfig".into(), "env LAB".into());
    target.insert(
        "tunnel".into(),
        json!({ "host": "jump", "localPort": free_port(), "remote": "127.0.0.1:6443", "identityFile": "env KEY" }),
    );
    let files = Arc::new(StandInFiles::default());
    let ctx = OpenCtx {
        files: files.clone(),
        ..context(&world, &secrets, ssh)
    };
    // The stand-in writes nothing, so the file is not found: the path is not shown.
    let failed = KubeKind.open(&target, ctx).await.map(drop).expect_err("a failure");
    assert_eq!(failed.error, "kubeconfig not found: [secret]");
    assert_eq!(
        files.paths(),
        ["/private/lab.kubeconfig", "/private/lab.tunnel.identityFile"]
    );
}

// test/identity-file.test.js: the key and the settings of the tunnel go to its ssh, and the handle keeps neither.
#[tokio::test]
async fn the_ssh_of_the_tunnel_gets_its_key_and_settings_and_the_handle_keeps_neither() {
    #[derive(Default)]
    struct Words(Mutex<Vec<(Option<String>, Vec<String>)>>);
    impl SshConnections for Words {
        fn open_master<'a>(&'a self, open: MasterOpen<'a>, _: &'a Env) -> Boxed<'a, Result<Master, OpenFailed>> {
            let words = (open.identity_file.map(str::to_owned), open.options.to_vec());
            self.0.lock().unwrap().push(words);
            Box::pin(std::future::ready(Ok(Master::default())))
        }
        fn close_master<'a>(&'a self, _: &'a str, _: &'a str, _: Option<i32>, _: &'a Env) -> Boxed<'a, ()> {
            Box::pin(std::future::ready(()))
        }
        fn check_master<'a>(&'a self, _: &'a str, _: &'a str, _: &'a Env) -> Boxed<'a, bool> {
            Box::pin(std::future::ready(true))
        }
    }
    let world = World::new();
    let mut target = world.target(free_port());
    target.insert(
        "tunnel".into(),
        json!({ "host": "jump", "localPort": free_port(), "remote": "127.0.0.1:6443",
            "identityFile": "/keys/k", "options": ["Port=2222", "User=ops"] }),
    );
    let ssh = Arc::new(Words::default());
    let opened = cluster::open_cluster(opening(&world, &target, ssh.clone()), &world.env)
        .await
        .expect("open")
        .handle;
    let expected = (
        Some("/keys/k".to_owned()),
        vec!["Port=2222".to_owned(), "User=ops".to_owned()],
    );
    assert_eq!(*ssh.0.lock().unwrap(), [expected]);
    assert_eq!(
        opened.tunnel,
        json!({ "host": "jump", "socket": world.at("s/tun-lab"), "pid": null })
    );
    close(&opened).await;
}

#[tokio::test]
async fn a_long_answer_of_version_still_probes_by_its_status() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let port = listener.local_addr().expect("a port").port();
    let server = tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (mut socket, _) = listener.accept().await.expect("a connection");
        let mut some = [0; 1024];
        let _ = socket.read(&mut some).await;
        let head = "HTTP/1.1 200 OK\r\ncontent-length: 100000\r\n\r\n";
        let _ = socket.write_all(head.as_bytes()).await;
        let _ = socket.write_all(&[b' '; 100_000]).await;
        let _ = socket.shutdown().await;
    });
    assert_eq!(cluster::probe_version(port, Duration::from_secs(10)).await, "up");
    server.await.expect("served");
}

/// Without a `kill` of the caller, the SIGKILL of a record of a group goes to the group.
#[tokio::test]
async fn a_stale_proxy_of_a_group_that_stays_gets_sigkill_with_its_group() {
    let world = World::new();
    let child = helper(STUBBORN, &["proxy", "x"]);
    let pid = pid_of(&child);
    record(&world, "kube-a.pid", pid, json!({ "group": true }));
    assert_eq!(reap(&world, None, 100).await, 1);
    until(|| !runs(pid)).await;
    end(child);
}

// --- a close that is given up or asked twice ---

/// `start` stops waiting for a close after its limit and lets it go: what was not closed is then closed by the drop.
#[tokio::test]
async fn a_close_that_is_dropped_half_way_leaves_nothing_behind_once_the_handle_goes() {
    let world = World::new()
        .with("KSP_FAKE_IGNORE_TERM", "1")
        .with("KSP_FAKE_SIGNALS", "/dev/null");
    let ssh = Arc::new(Ssh::default());
    let target = world.tunnelled(free_port(), free_port());
    let opened = cluster::open_cluster(opening(&world, &target, ssh.clone()), &world.env)
        .await
        .expect("open");
    let pid = opened.handle.pid().expect("a pid");
    let long = Duration::from_secs(60);
    let given_up = tokio::time::timeout(Duration::from_millis(100), opened.handle.close(long, long)).await;
    assert!(given_up.is_err(), "the proxy ignores SIGTERM, so the close still waits");
    drop(opened);
    until(|| !runs(pid)).await;
    until(|| ssh.done.lock().unwrap().iter().any(|did| did.starts_with("close jump"))).await;
    assert!(fs::metadata(world.at("s/kube-lab.pid")).is_err());
}

#[tokio::test]
async fn a_second_close_returns_only_when_the_first_has_ended() {
    let world = World::new()
        .with("KSP_FAKE_IGNORE_TERM", "1")
        .with("KSP_FAKE_SIGNALS", "/dev/null");
    let ssh = Arc::new(Ssh::default());
    let target = world.tunnelled(free_port(), free_port());
    let opened = cluster::open_cluster(opening(&world, &target, ssh.clone()), &world.env)
        .await
        .expect("open");
    let pid = opened.handle.pid().expect("a pid");
    let grace = Duration::from_millis(500);
    tokio::join!(opened.handle.close(grace, grace), async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        opened.handle.close(grace, grace).await;
        assert!(session::pid_gone(pid), "the proxy is gone and waited for");
        assert!(ssh.done.lock().unwrap().iter().any(|did| did.starts_with("close jump")));
        assert!(fs::metadata(world.at("s/kube-lab.pid")).is_err());
    });
    let closes = ssh
        .done
        .lock()
        .unwrap()
        .iter()
        .filter(|did| did.starts_with("close"))
        .count();
    assert_eq!(closes, 1);
}

/// The SIGKILL of a close is waited for, so that the port is free when the close returns.
#[tokio::test]
async fn a_close_returns_only_when_the_proxy_it_killed_is_gone() {
    let world = World::new()
        .with("KSP_FAKE_IGNORE_TERM", "1")
        .with("KSP_FAKE_SIGNALS", "/dev/null");
    let target = world.target(free_port());
    let opened = open(&world, &target).await.expect("open").handle;
    let pid = opened.pid().expect("a pid");
    opened.close(Duration::ZERO, Duration::from_secs(20)).await;
    assert!(session::pid_gone(pid));
}

// --- the port of the proxy ---

/// An ssh whose login takes so long that another program takes the port of the proxy meanwhile.
struct Takes(u16, Mutex<Option<TcpListener>>);

impl SshConnections for Takes {
    fn open_master<'a>(&'a self, _: MasterOpen<'a>, _: &'a Env) -> Boxed<'a, Result<Master, OpenFailed>> {
        *self.1.lock().unwrap() = Some(TcpListener::bind(("127.0.0.1", self.0)).expect("the port"));
        Box::pin(std::future::ready(Ok(Master::default())))
    }
    fn close_master<'a>(&'a self, _: &'a str, _: &'a str, _: Option<i32>, _: &'a Env) -> Boxed<'a, ()> {
        Box::pin(std::future::ready(()))
    }
    fn check_master<'a>(&'a self, _: &'a str, _: &'a str, _: &'a Env) -> Boxed<'a, bool> {
        Box::pin(std::future::ready(true))
    }
}

#[tokio::test]
async fn a_port_that_is_taken_while_the_tunnel_logs_in_starts_no_proxy() {
    let world = World::new();
    let started = world.at("args");
    let world = world.with("KSP_FAKE_ARGS", &started);
    let port = free_port();
    let target = world.tunnelled(port, free_port());
    let ssh = Arc::new(Takes(port, Mutex::new(None)));
    let opened = cluster::open_cluster(opening(&world, &target, ssh), &world.env).await;
    assert_eq!(error_of(opened), format!("port {port} is already in use"));
    assert!(world.lines("args").is_empty(), "kubectl was not started");
}

/// A program that takes the port after the proxy was started answers in its place, and the proxy ends, as one whose
/// port is taken does: that answer is not the proxy's.
#[tokio::test]
async fn a_proxy_that_ended_did_not_start_whoever_answers_on_its_port() {
    let world = World::new().with("KSP_FAKE_NO_LISTEN", "1");
    let started = world.at("args");
    let world = world.with("KSP_FAKE_ARGS", &started);
    let port = free_port();
    let target = world.target(port);
    let pid_file = world.at("s/kube-lab.pid");
    let stranger = async {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        until(|| !world.lines("args").is_empty() && fs::metadata(&pid_file).is_ok()).await;
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
            .await
            .expect("the port");
        loop {
            let (mut socket, _) = listener.accept().await.expect("a connection");
            let mut request = [0; 1024];
            // The look whether something listens sends nothing.
            if matches!(socket.read(&mut request).await, Ok(0) | Err(_)) {
                continue;
            }
            let record = js::parse(&fs::read_to_string(&pid_file).expect("the record")).expect("JSON");
            let pid = i32::try_from(record["pid"].as_i64().expect("a pid")).expect("a pid");
            session::signal(pid, libc::SIGKILL).expect("the proxy");
            until(|| session::pid_gone(pid)).await;
            let answer = "HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}";
            let _ = socket.write_all(answer.as_bytes()).await;
        }
    };
    let opened = tokio::select! {
        opened = open(&world, &target) => opened,
        () = stranger => unreachable!("it never ends"),
    };
    assert_eq!(error_of(opened), "kubectl proxy did not start; see kube-lab.log");
}

/// A server that sends `head` and then `rest`, and keeps the connection.
async fn answers_with(head: &'static str, cut: bool) -> (u16, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let port = listener.local_addr().expect("a port").port();
    let server = tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (mut socket, _) = listener.accept().await.expect("a connection");
        let mut some = [0; 1024];
        let _ = socket.read(&mut some).await;
        let _ = socket.write_all(head.as_bytes()).await;
        if cut {
            let _ = socket.shutdown().await;
        }
        std::future::pending::<()>().await;
    });
    (port, server)
}

#[tokio::test]
async fn the_probe_goes_by_the_status_at_the_head_whatever_the_body_does() {
    for (head, cut, state) in [
        ("HTTP/1.1 200 OK\r\ncontent-length: 100\r\n\r\n{", false, "up"),
        ("HTTP/1.1 200 OK\r\ncontent-length: 100\r\n\r\n{", true, "up"),
        ("HTTP/1.1 401 x\r\ncontent-length: 100\r\n\r\n", false, "auth"),
    ] {
        let (port, server) = answers_with(head, cut).await;
        let from = Instant::now();
        assert_eq!(
            cluster::probe_version(port, Duration::from_secs(20)).await,
            state,
            "{head}"
        );
        assert!(from.elapsed() < Duration::from_secs(10));
        server.abort();
    }
}

// --- the stop of the screen ---

#[tokio::test]
async fn a_stop_that_came_before_the_spawn_or_comes_after_the_open_signals_nothing() {
    for before in [true, false] {
        let world = World::new();
        let signals = world.at("signals");
        let world = world.with("KSP_FAKE_SIGNALS", &signals);
        let target = world.target(free_port());
        let (send, stop) = watch::channel(before);
        let screen = Opening {
            group: true,
            screen_stop: Some(stop),
            run_stop: None,
            ..opening(&world, &target, Arc::new(StandInSsh::default()))
        };
        let opened = cluster::open_cluster(screen, &world.env).await.expect("open");
        send.send_replace(true);
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(runs(opened.handle.pid().expect("a pid")), "before={before}");
        assert_eq!(world.lines("signals"), ["started"], "before={before}");
        close(&opened.handle).await;
    }
}

#[tokio::test]
async fn a_stop_while_the_proxy_starts_reaches_what_it_started_too() {
    let world = World::new().with("KSP_FAKE_NO_LISTEN", "1");
    let (signals, browsers) = (world.at("signals"), world.at("browsers"));
    let world = world
        .with("KSP_FAKE_SIGNALS", &signals)
        .with("KSP_FAKE_BROWSER", &browsers);
    let target = world.target(free_port());
    let (send, stop) = watch::channel(false);
    let screen = Opening {
        group: true,
        screen_stop: Some(stop),
        run_stop: None,
        ..opening(&world, &target, Arc::new(StandInSsh::default()))
    };
    let env = world.env.clone();
    let (opened, browser) = tokio::join!(cluster::open_cluster(screen, &env), async {
        until(|| world.lines("signals") == ["started"]).await;
        let browser: i32 = world.lines("browsers")[0].parse().expect("a pid");
        send.send_replace(true);
        browser
    });
    assert!(opened.is_err());
    until(|| !runs(browser)).await;
}

#[tokio::test]
async fn doctor_ends_at_once_when_the_run_is_stopped() {
    let silent = TcpListener::bind(("127.0.0.1", 0)).expect("a port");
    let port = silent.local_addr().expect("an address").port();
    let world = World::new();
    let at = Opened {
        target: world.target(port),
        ..Opened::default()
    };
    let (_send, stop) = watch::channel(true);
    let from = Instant::now();
    let check = KubeKind
        .doctor(CheckCtx {
            env: &world.env,
            secrets: &world.env,
            time_limit: Duration::from_secs(60),
            stop,
            opened: &at,
            extra_ca_bundle: None,
        })
        .await;
    assert_eq!(check.detail, "no answer in time, or the check was stopped");
    assert!(from.elapsed() < Duration::from_secs(30));
}

/// A port that something is bound to without listening takes no connection, and no ssh could forward from it.
#[tokio::test]
async fn a_tunnel_port_that_is_held_and_takes_no_connection_stops_before_ssh() {
    let held = tokio::net::TcpSocket::new_v4().expect("a socket");
    held.bind("127.0.0.1:0".parse().expect("an address")).expect("a port");
    let local = held.local_addr().expect("an address").port();
    let world = World::new();
    let secrets = Env::from_iter([("P".to_owned(), "secret".to_owned())]);
    let mut target = world.target(free_port());
    target.insert(
        "tunnel".into(),
        json!({ "host": "jump", "localPort": local, "remote": "127.0.0.1:6443", "passwordEnv": "P" }),
    );
    let ssh = Arc::new(Ssh::default());
    let ctx = OpenCtx {
        askpass: Some(&Helper),
        ..context(&world, &secrets, ssh.clone())
    };
    let failed = KubeKind.open(&target, ctx).await.map(drop).expect_err("a failure");
    assert_eq!(failed.error, format!("port {local} of its tunnel is already in use"));
    assert!(ssh.done.lock().unwrap().is_empty());
}
