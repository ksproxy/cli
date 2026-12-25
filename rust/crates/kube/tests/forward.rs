//! The second kubectl proxy of a cluster, the one of its port forwards (test/kube-forward.test.js), with a stand-in
//! kubectl that serves a fake API server on the socket file.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use ksp_base::password_login::{Found, NotFound};
use ksp_base::traits::PlaceFile;
use ksp_base::traits::{AskLogin, Askpass, Boxed, Master, MasterOpen, OpenFailed, SecretFiles, SshConnections};
use ksp_base::{Env, Object, answers, js, login_texts, session, stand_ins::StandInFiles, started};
use ksp_kube::cluster;
use ksp_kube::forward::{
    self, ForwardHandle, ForwardOpen, ForwardOptions, Forwards, Keys, KubeForwards, Place, TunnelPassword,
    accept_paths, open_forward, probe_path, proxy_args,
};
use ksp_kube::pod_stream::reasons;
use ksp_kube::routes::Access;
use serde_json::{Value, json};
use std::fs;
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::watch;

#[path = "common/api.rs"]
mod api;
#[path = "common/ports.rs"]
mod ports;

fn set(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// The objects of the fake API server from their JSON, as the JavaScript stand-in takes them.
fn objects_of(text: &str) -> api::Objects {
    let given = js::parse(text).expect("JSON");
    let mut out = api::Objects::default().with("/version", 200, json!({ "gitVersion": "v1.31.2" }));
    for (path, found) in given.as_object().cloned().unwrap_or_default() {
        let status = u16::try_from(found[0].as_u64().expect("a status")).expect("a status");
        out = out.with(&path, status, found[1].clone());
    }
    out
}

/// Not a test: the program that `common/fake-kubectl.sh` runs. Without its variable it does nothing.
#[test]
fn fake_kubectl() {
    if set("KSP_EXE").is_none() {
        return;
    }
    let args: Vec<String> = std::env::args().skip_while(|a| a != "--").skip(1).collect();
    let value = |name: &str| {
        args.iter()
            .find_map(|a| a.strip_prefix(&format!("--{name}=")).map(str::to_owned))
    };
    if let Some(file) = set("KSP_FAKE_ENV") {
        let seen = format!(
            "{} KUBERC={} KUBECTL_KUBERC={}\n",
            args.join(" "),
            set("KUBERC").unwrap_or_default(),
            set("KUBECTL_KUBERC").unwrap_or_default()
        );
        fs::write(file, seen).expect("a log");
    }
    if let Some(code) = set("KSP_FAKE_EXIT") {
        eprint!("{}", set("KSP_FAKE_SAY").unwrap_or_default());
        ksp_base::started::exit(code.parse().expect("a code"));
    }
    let socket = value("unix-socket").expect("a socket");
    let mut objects = objects_of(&set("KSP_FAKE_API").unwrap_or_else(|| "{}".into()));
    if let Some(port) = set("KSP_FAKE_PORT") {
        objects.ports.insert(6379, port.parse().expect("a port"));
    }
    objects.accept = value("accept-paths").map(|list| list.split(',').map(str::to_owned).collect());
    objects.reject = value("reject-methods");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime");
    runtime.block_on(async move {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate()).expect("a handler");
        let slow = set("KSP_FAKE_SLOW").and_then(|ms| ms.parse().ok()).unwrap_or(0);
        tokio::time::sleep(Duration::from_millis(slow)).await;
        // A proxy that takes a request and never answers it, and says in a file that one came.
        let _api = match set("KSP_FAKE_SILENT") {
            Some(asked) => {
                let listener = tokio::net::UnixListener::bind(&socket).expect("the socket");
                tokio::spawn(async move {
                    let mut held = Vec::new();
                    loop {
                        let (mut one, _) = listener.accept().await.expect("a connection");
                        let mut some = [0; 1024];
                        if matches!(one.read(&mut some).await, Ok(1..)) {
                            fs::write(&asked, "asked").expect("a note");
                        }
                        held.push(one);
                    }
                });
                None
            }
            None => Some(api::serve(&socket, objects, "forward")),
        };
        let ignore = set("KSP_FAKE_IGNORE_TERM").is_some();
        let ended = async {
            loop {
                term.recv().await;
                if !ignore {
                    return;
                }
            }
        };
        tokio::select! {
            () = ended => {}
            () = tokio::time::sleep(Duration::from_secs(600)) => {}
        }
    });
    ksp_base::started::exit(0);
}

struct World {
    dir: String,
    env: Env,
}

impl World {
    fn new() -> World {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let tmp = fs::canonicalize("/tmp").expect("/tmp");
        let dir = format!(
            "{}/kf-{}-{}",
            tmp.display(),
            tmp_names::tag(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        );
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(format!("{dir}/session")).expect("a folder");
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

    fn target(&self) -> Object {
        object(json!({ "name": "k8s-dev", "kubeconfig": self.at("kc.yaml") }))
    }

    fn tunnelled(&self, local: u16) -> Object {
        let mut target = self.target();
        target.insert(
            "tunnel".into(),
            json!({ "host": "bastion2", "localPort": local, "remote": "127.0.0.1:6443" }),
        );
        target
    }

    /// What is in the folder of the sockets.
    fn sockets(&self) -> Vec<String> {
        let entries = fs::read_dir(self.at("s")).map(|entries| entries.flatten().collect::<Vec<_>>());
        let entries = entries.unwrap_or_default();
        entries
            .iter()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect()
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn object(value: Value) -> Object {
    value.as_object().cloned().expect("an object")
}

fn place() -> Place {
    Place {
        namespace: "billing".into(),
        service: "cache".into(),
        pod: None,
        port: 6379,
    }
}

const SERVICE: &str = r#"{"/api/v1/namespaces/billing/services/cache":[200,{}]}"#;

fn options(world: &World) -> ForwardOptions {
    ForwardOptions {
        session_dir: world.at("session"),
        own_tunnel: false,
        version: false,
        start_ms: 20_000,
        stop: watch::channel(false).1,
        again: false,
        password: None,
        keys: None,
    }
}

/// The ssh connections of a test.
#[derive(Default)]
struct Ssh {
    done: Mutex<Vec<String>>,
    fails: bool,
    /// The text of its failure, when not the usual one.
    says: Option<&'static str>,
}

impl SshConnections for Ssh {
    fn open_master<'a>(&'a self, open: MasterOpen<'a>, _: &'a Env) -> Boxed<'a, Result<Master, OpenFailed>> {
        let value = open.login.as_ref().map(|login| login.value.to_owned());
        self.done.lock().unwrap().push(format!(
            "open {} batch={} login={value:?} key={:?} {}",
            open.host,
            open.batch,
            open.identity_file,
            (open.hide)("/private/forward k8s-dev.tunnel.identityFile"),
        ));
        let result = if self.fails {
            Err(OpenFailed {
                error: self.says.unwrap_or("ssh exited with code 255").into(),
                gave_secret: value.map(|_| "P".into()),
                late: false,
            })
        } else {
            Ok(Master::default())
        };
        Box::pin(std::future::ready(result))
    }
    fn close_master<'a>(&'a self, _: &'a str, host: &'a str, _: Option<i32>, _: &'a Env) -> Boxed<'a, ()> {
        self.done.lock().unwrap().push(format!("close {host}"));
        Box::pin(std::future::ready(()))
    }
    fn check_master<'a>(&'a self, _: &'a str, _: &'a str, _: &'a Env) -> Boxed<'a, bool> {
        Box::pin(std::future::ready(true))
    }
}

async fn open_with(world: &World, target: &Object, options: ForwardOptions, ssh: Arc<Ssh>) -> ForwardOpen {
    let ssh: Arc<dyn SshConnections> = ssh;
    open_forward(target, &[place()], &options, &ssh, &world.env).await
}

async fn open(world: &World) -> ForwardOpen {
    open_with(world, &world.target(), options(world), Arc::default()).await
}

fn handle(opened: ForwardOpen) -> Arc<ForwardHandle> {
    assert!(opened.handle.is_some(), "{}", opened.error);
    opened.handle.expect("a handle")
}

fn program(name: &str) -> Command {
    let env = Env::from_iter([("PATH".to_owned(), "/usr/bin:/bin".to_owned())]);
    ksp_base::exec::command(name, &env)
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

fn runs(pid: i32) -> bool {
    let command = output(program("ps").args(["-o", "stat=", "-p", &pid.to_string()])).expect("ps");
    let state = String::from_utf8_lossy(&command.stdout);
    !js::trim(&state).is_empty() && !js::trim(&state).starts_with('Z')
}

fn group_of(pid: i32) -> String {
    let command = output(program("ps").args(["-o", "pgid=", "-p", &pid.to_string()])).expect("ps");
    js::trim(&String::from_utf8_lossy(&command.stdout)).to_owned()
}

async fn until(check: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < end, "not within 20 s");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

const LIMIT: Duration = Duration::from_millis(5000);

/// A port that nothing listens on, given to one test once.
fn free_port() -> u16 {
    ports::free_port(12_000)
}

#[test]
fn the_accept_paths_the_probe_path_and_the_words_answer_as_node() {
    let places = |value: &Value| -> Vec<Place> {
        value
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .map(|p| Place::of(&object(p.clone())))
            .collect()
    };
    let module = "kinds.kubernetes.forward";
    answers::check(module, "forwardAcceptPaths", |a| {
        let version = a.get(1).is_some_and(js::is_truthy);
        Ok(accept_paths(&places(&a[0]), version).into())
    });
    answers::check(module, "probePath", |a| {
        Ok(probe_path(&Place::of(&object(a[0].clone()))).into())
    });
    answers::check(module, "forwardProxyArgs", |a| {
        let version = a.get(3).is_some_and(js::is_truthy);
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        Ok(json!(proxy_args(&text(&a[0]), &text(&a[1]), &places(&a[2]), version)))
    });
}

#[tokio::test]
async fn the_proxy_starts_on_a_socket_file_in_a_group_of_its_own_with_no_kuberc_and_close_ends_it_all() {
    let world = World::new();
    let seen = world.at("seen");
    let world = world
        .with("KSP_FAKE_ENV", &seen)
        .with("KSP_FAKE_API", SERVICE)
        .with("KUBERC", "/home/x/kuberc");
    let opened = open(&world).await;
    assert_eq!((opened.problem.as_deref(), opened.version.as_deref()), (None, None));
    let handle = handle(opened);
    let socket = world.at("s/kfw-k8s-dev");
    assert_eq!(handle.socket(), socket);
    assert_eq!(fs::metadata(world.at("s")).unwrap().permissions().mode() & 0o777, 0o700);
    let pid = handle.pid().expect("a pid");
    assert_eq!(group_of(pid), pid.to_string());
    let words = fs::read_to_string(&seen).unwrap();
    assert!(
        words.starts_with(&format!(
            "--kubeconfig {} proxy --unix-socket={socket} --accept-paths=^/api/v1/namespaces/billing/services/cache$,",
            world.at("kc.yaml")
        )),
        "{words}"
    );
    assert!(
        words.ends_with("--reject-methods=^(POST|PUT|PATCH|DELETE)$ KUBERC=off KUBECTL_KUBERC=false\n"),
        "{words}"
    );
    let record = fs::read_to_string(world.at("s/fwd-k8s-dev.pid")).unwrap();
    assert!(
        record.starts_with(&format!("{{\"pid\":{pid},\"startedAt\":")),
        "{record}"
    );
    assert!(
        record.ends_with(",\"program\":\"fake-kubectl.sh\",\"group\":true}\n"),
        "{record}"
    );
    assert_eq!(forward::forward_health(&handle, &place(), None).await, None);
    handle.close(LIMIT).await;
    handle.close(LIMIT).await;
    assert!(!runs(pid));
    assert!(world.sockets().is_empty(), "{:?}", world.sockets());
    assert_eq!(
        forward::forward_health(&handle, &place(), None).await,
        Some(reasons::PROXY_GONE)
    );
}

#[tokio::test]
async fn with_the_version_it_is_the_first_answer_and_a_missing_kubeconfig_is_said_without_its_path() {
    let world = World::new().with("KSP_FAKE_API", SERVICE);
    let mut with_version = options(&world);
    with_version.version = true;
    let opened = open_with(&world, &world.target(), with_version.clone(), Arc::default()).await;
    assert_eq!(
        (opened.problem.as_deref(), opened.version.as_deref()),
        (None, Some("v1.31.2"))
    );
    handle(opened).close(LIMIT).await;
    for body in [r#"{"/version":[200,{}]}"#, r#"{"/version":[200,{"gitVersion":""}]}"#] {
        let world = World::new().with("KSP_FAKE_API", body);
        let mut options = options(&world);
        options.version = true;
        let opened = open_with(&world, &world.target(), options, Arc::default()).await;
        assert_eq!(opened.problem.as_deref(), Some(reasons::ANSWER), "{body}");
        handle(opened).close(LIMIT).await;
    }
    let mut target = world.target();
    target.insert("kubeconfig".into(), world.at("nope.yaml").into());
    let opened = open_with(&world, &target, with_version, Arc::default()).await;
    assert_eq!(opened.error, "its kubeconfig file is not found");
    assert!(world.sockets().is_empty());
}

#[tokio::test]
async fn a_socket_file_of_an_earlier_run_is_replaced_and_a_bad_first_answer_is_given() {
    let forbidden = r#"{"/api/v1/namespaces/billing/services/cache":[403,{}]}"#;
    let world = World::new().with("KSP_FAKE_API", forbidden);
    fs::create_dir_all(world.at("s")).unwrap();
    fs::write(world.at("s/kfw-k8s-dev"), "left").unwrap();
    let opened = open(&world).await;
    assert_eq!(opened.problem.as_deref(), Some(reasons::FORBIDDEN));
    let handle = handle(opened);
    assert_eq!(
        forward::forward_health(&handle, &place(), None).await,
        Some(reasons::FORBIDDEN)
    );
    handle.close(LIMIT).await;
    // A service that is not there yet counts as one that works.
    let world = World::new();
    let opened = open(&world).await;
    assert_eq!(opened.problem, None);
}

const NOT_STARTED: &str = "the kubectl proxy of the forwards did not start; see fwd-k8s-dev.log";

#[tokio::test]
async fn a_kubectl_that_exits_is_missing_or_does_not_listen_in_time_leaves_nothing() {
    let exits = World::new().with("KSP_FAKE_EXIT", "1");
    let opened = open(&exits).await;
    assert_eq!(opened.error, NOT_STARTED);
    assert!(exits.sockets().is_empty(), "{:?}", exits.sockets());

    let missing = World::new().with("KSPROXY_KUBECTL", "/nonexistent/kubectl");
    assert_eq!(open(&missing).await.error, NOT_STARTED);
    assert!(missing.sockets().is_empty());

    let slow = World::new().with("KSP_FAKE_SLOW", "60000");
    let mut short = options(&slow);
    short.start_ms = 300;
    let opened = open_with(&slow, &slow.target(), short, Arc::default()).await;
    assert_eq!(opened.error, NOT_STARTED);
    assert!(slow.sockets().is_empty());
}

#[tokio::test]
async fn a_stop_while_the_proxy_starts_ends_the_start_at_once_and_one_before_it_starts_nothing() {
    let world = World::new().with("KSP_FAKE_SLOW", "60000");
    let (send, stop) = watch::channel(false);
    let mut stopping = options(&world);
    stopping.stop = stop;
    stopping.start_ms = 60_000;
    let target = world.target();
    let started = Instant::now();
    let pid_file = world.at("s/fwd-k8s-dev.pid");
    let (opened, pid) = tokio::join!(open_with(&world, &target, stopping.clone(), Arc::default()), async {
        until(|| fs::read_to_string(&pid_file).is_ok_and(|text| text.ends_with('\n'))).await;
        let record = js::parse(&fs::read_to_string(&pid_file).unwrap()).unwrap();
        send.send_replace(true);
        i32::try_from(record["pid"].as_i64().unwrap()).unwrap()
    });
    assert!(opened.handle.is_none());
    assert!(started.elapsed() < Duration::from_secs(30));
    assert!(!runs(pid));
    assert!(world.sockets().is_empty());
    let world = World::new().with("KSP_FAKE_ENV", "/nonexistent/never-written");
    let mut stopped = options(&world);
    stopped.stop = stopping.stop;
    let opened = open_with(&world, &world.target(), stopped, Arc::default()).await;
    assert!(opened.handle.is_none());
    assert!(world.sockets().is_empty());
    assert!(
        fs::metadata(world.at("session/fwd-k8s-dev.log")).is_err(),
        "no proxy was started"
    );
}

#[tokio::test]
async fn with_the_own_tunnel_a_proxy_that_did_not_start_is_told_by_the_last_lines_of_its_log() {
    let say = "error: invalid configuration: context \"ops-admin\" does not exist\nUnable to connect to the server: dial tcp 192.0.2.7:6443: lookup api.internal.example.com on 192.0.2.1:53\ntoken abc123 was refused\n";
    let world = World::new().with("KSP_FAKE_EXIT", "1").with("KSP_FAKE_SAY", say);
    let ssh = Arc::new(Ssh::default());
    let mut own = options(&world);
    own.own_tunnel = true;
    let opened = open_with(&world, &world.tunnelled(free_port()), own, ssh.clone()).await;
    assert_eq!(
        opened.error,
        format!(
            "the kubectl proxy of the forwards did not start{}",
            forward::tail_text(say.as_bytes())
        )
    );
    for part in ["ops-admin", "192.0.2", "internal", "abc123"] {
        assert!(!opened.error.contains(part), "{}", opened.error);
    }
    let done = ssh.done.lock().unwrap().clone();
    assert_eq!(done.len(), 2);
    assert_eq!(done[1], "close bastion2");
    assert_eq!(forward::tail_text(b""), ", and said nothing");
    assert_eq!(forward::tail_text(b"\n\n"), ", and said nothing");
}

#[tokio::test]
async fn a_proxy_that_ignores_sigterm_is_killed_within_the_limit_of_the_close() {
    let world = World::new().with("KSP_FAKE_IGNORE_TERM", "1");
    let handle = handle(open(&world).await);
    let pid = handle.pid().expect("a pid");
    let started = Instant::now();
    handle.close(Duration::from_millis(1200)).await;
    assert!(!runs(pid));
    assert!(started.elapsed() < Duration::from_secs(20));
    assert!(world.sockets().is_empty());
}

#[tokio::test]
async fn a_proxy_of_the_forwards_that_a_killed_run_left_is_stopped_by_its_pid_file_with_its_group() {
    for ignore in [false, true] {
        let world = World::new();
        let world = if ignore {
            world.with("KSP_FAKE_IGNORE_TERM", "1")
        } else {
            world
        };
        let handle = handle(open(&world).await);
        let pid = handle.pid().expect("a pid");
        let killed: cluster::Kill = Arc::new(|pid, number| {
            if pid < 0 {
                session::signal_group(-pid, number)
            } else {
                session::signal(pid, number)
            }
        });
        let reaped = cluster::reap_stale_proxies(&world.at("s"), Some(killed), Duration::from_millis(300)).await;
        assert_eq!(reaped, 1);
        until(|| !runs(pid)).await;
        handle.close(LIMIT).await;
    }
}

#[tokio::test]
async fn a_step_that_fails_gives_a_failure_and_leaves_nothing() {
    let long = World::new().with("KSPROXY_STATE_DIR", &format!("/tmp/{}", "d".repeat(90)));
    let opened = open(&long).await;
    assert!(opened.error.starts_with("socket path too long ("), "{}", opened.error);
    let gone = World::new();
    fs::remove_dir_all(gone.at("session")).unwrap();
    let opened = open(&gone).await;
    assert!(opened.error.starts_with("ENOENT"), "{}", opened.error);
    assert!(gone.sockets().is_empty());
}

#[tokio::test]
async fn a_port_of_the_own_tunnel_that_is_held_stops_before_ssh_runs_and_gets_no_connection() {
    let world = World::new();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    let ssh = Arc::new(Ssh::default());
    let mut own = options(&world);
    own.own_tunnel = true;
    let opened = open_with(&world, &world.tunnelled(port), own, ssh.clone()).await;
    assert_eq!(opened.error, format!("port {port} of its tunnel is already in use"));
    assert!(ssh.done.lock().unwrap().is_empty());
    assert!(listener.accept().is_err(), "no connection was made");
}

// --- the saved password of the own tunnel, and files from a source ---

struct Helper(Option<&'static str>);

impl Askpass for Helper {
    fn login(&self, _: &str, _: &str, _: &str, _: bool) -> Result<Box<dyn AskLogin>, String> {
        Err("not asked here".into())
    }
    fn problem(&self, _: &Object, _: bool) -> Option<String> {
        self.0.map(str::to_owned)
    }
    fn worked(&self, _: &Object) {}
    fn failed(&self, _: &Object) {}
}

struct Values(Option<NotFound>);

impl Access for Values {
    fn lookup<'a>(&'a self, name: &'a str, _: &'a str) -> Boxed<'a, Result<Found, NotFound>> {
        let found = match &self.0 {
            Some(missing) => Err(missing.clone()),
            None => Ok(Found {
                value: format!("value of {name}"),
                from: "env".into(),
            }),
        };
        Box::pin(std::future::ready(found))
    }
    fn say(&self, _: &str, _: &str) {}
}

#[tokio::test]
async fn an_own_tunnel_with_a_saved_password_logs_in_opens_with_the_key_alone_or_fails() {
    let missing = NotFound {
        error: "secrets P is not set".into(),
        unasked: true,
    };
    // (problem of the memory, the value missing, ssh fails, with a key) and what comes of it
    type Row = (Option<&'static str>, bool, bool, bool, &'static str, &'static str);
    let rows: [Row; 6] = [
        (
            None,
            false,
            false,
            true,
            "open bastion2 batch=false login=Some(\"value of P\") key=Some(\"/keys/k\")",
            "",
        ),
        (
            None,
            false,
            true,
            true,
            "open bastion2 batch=false login=Some(\"value of P\")",
            "ssh tunnel: ssh exited with code 255",
        ),
        (
            None,
            true,
            false,
            true,
            "open bastion2 batch=true login=None key=Some(\"/keys/k\")",
            "",
        ),
        (
            None,
            true,
            true,
            true,
            "open bastion2 batch=true login=None",
            "KEY_ALONE",
        ),
        (None, true, false, false, "", "ssh tunnel: secrets P is not set"),
        (
            Some("the server refused it"),
            false,
            false,
            true,
            "",
            "ssh tunnel: the server refused it",
        ),
    ];
    for (problem, not_found, fails, has_key, asked, error) in rows {
        let world = World::new();
        let ssh = Arc::new(Ssh {
            fails,
            ..Ssh::default()
        });
        let mut target = world.tunnelled(free_port());
        target["tunnel"]["passwordEnv"] = "P".into();
        if has_key {
            target["tunnel"]["identityFile"] = "/keys/k".into();
        }
        let mut own = options(&world);
        own.own_tunnel = true;
        own.password = Some(TunnelPassword {
            askpass: Arc::new(Helper(problem)),
            name: "the tunnel of k8s-dev".into(),
            access: Arc::new(Values(not_found.then(|| missing.clone()))),
        });
        let opened = open_with(&world, &target, own, ssh.clone()).await;
        let done = ssh.done.lock().unwrap().clone();
        match asked {
            "" => assert!(done.is_empty(), "{done:?}"),
            asked => assert!(done[0].starts_with(asked), "{done:?}"),
        }
        match error {
            "KEY_ALONE" => assert_eq!(
                opened.error,
                format!(
                    "ssh tunnel: {}",
                    login_texts::key_alone_text("ssh exited with code 255", "secrets P is not set")
                )
            ),
            error => assert_eq!(opened.error, error),
        }
        let from_the_value = !not_found && problem.is_none();
        assert_eq!(opened.from.as_deref(), from_the_value.then_some("env"));
        assert_eq!(opened.gave_secret.is_some(), from_the_value && fails);
        if let Some(handle) = opened.handle {
            handle.close(LIMIT).await;
        }
    }
}

#[tokio::test]
async fn a_kubeconfig_and_a_key_from_a_source_are_written_under_the_name_of_the_forwards_and_removed() {
    let world = World::new();
    let ssh = Arc::new(Ssh::default());
    let mut target = world.tunnelled(free_port());
    target.insert("kubeconfig".into(), "env LAB".into());
    target["tunnel"]["identityFile"] = "env KEY".into();
    let files = Arc::new(StandInFiles::default());
    let mut own = options(&world);
    own.own_tunnel = true;
    own.keys = Some(Keys {
        files: files.clone(),
        access: Some(Arc::new(Values(None))),
        name: "the tunnel of k8s-dev".into(),
    });
    // The stand-in writes nothing, so the kubeconfig is not found: the failure removes what was written.
    let opened = open_with(&world, &target, own.clone(), ssh).await;
    assert_eq!(opened.error, "its kubeconfig file is not found");
    assert!(files.paths().is_empty(), "{:?}", files.paths());
    // Without a lookup, as at a reconnect without one, the value is not looked up.
    own.keys = Some(Keys {
        files,
        access: None,
        name: String::new(),
    });
    let opened = open_with(&world, &target, own.clone(), Arc::default()).await;
    assert_eq!(opened.error, "LAB was not looked up for this connection");
    // Nor without private files at all.
    own.keys = None;
    let opened = open_with(&world, &target, own, Arc::default()).await;
    assert_eq!(opened.error, "LAB was not looked up for this connection");
}

#[tokio::test]
async fn dropping_a_handle_or_a_start_under_way_ends_the_proxy_and_the_tunnel() {
    let world = World::new();
    let ssh = Arc::new(Ssh::default());
    let mut own = options(&world);
    own.own_tunnel = true;
    let handle = handle(open_with(&world, &world.tunnelled(free_port()), own, ssh.clone()).await);
    let pid = handle.pid().expect("a pid");
    drop(handle);
    assert!(!runs(pid));
    until(|| ssh.done.lock().unwrap().len() == 2).await;
    assert!(world.sockets().is_empty(), "{:?}", world.sockets());

    let world = world.with("KSP_FAKE_SLOW", "60000");
    let pid_file = world.at("s/fwd-k8s-dev.pid");
    let target = world.target();
    let pid = tokio::select! {
        _ = open_with(&world, &target, options(&world), Arc::default()) => panic!("opened"),
        pid = async {
            until(|| fs::read_to_string(&pid_file).is_ok_and(|text| text.ends_with('\n'))).await;
            let record = js::parse(&fs::read_to_string(&pid_file).unwrap()).unwrap();
            i32::try_from(record["pid"].as_i64().unwrap()).unwrap()
        } => pid,
    };
    until(|| !runs(pid)).await;
    assert!(world.sockets().is_empty());
}

/// Private files as the real ones: a path is hidden also once its file is removed.
struct Kept;

impl SecretFiles for Kept {
    fn place<'a>(&'a self, file: PlaceFile<'a>) -> Boxed<'a, Result<String, String>> {
        let made = format!("/private/{}.{}", file.target, file.key);
        Box::pin(std::future::ready(Ok(made)))
    }
    fn hide(&self, text: &str) -> String {
        text.replace("/private/forward k8s-dev.tunnel.identityFile", "[secret]")
    }
    fn remove_target(&self, _: &str) -> bool {
        true
    }
    fn paths(&self) -> Vec<String> {
        Vec::new()
    }
}

#[tokio::test]
async fn the_path_of_a_private_file_is_not_said_in_a_failure() {
    let world = World::new();
    let ssh = Arc::new(Ssh {
        fails: true,
        says: Some("Load key /private/forward k8s-dev.tunnel.identityFile: bad permissions"),
        ..Ssh::default()
    });
    let mut target = world.tunnelled(free_port());
    target["tunnel"]["identityFile"] = "env KEY".into();
    let mut own = options(&world);
    own.own_tunnel = true;
    own.keys = Some(Keys {
        files: Arc::new(Kept),
        access: Some(Arc::new(Values(None))),
        name: "the tunnel of k8s-dev".into(),
    });
    let opened = open_with(&world, &target, own, ssh).await;
    assert_eq!(opened.error, "ssh tunnel: Load key [secret]: bad permissions");
}

/// What the routes use: the proxy through `Forwards`, and a stream to a port of a pod through it.
#[tokio::test]
async fn the_forwards_of_the_routes_open_the_proxy_a_stream_through_it_and_close_it() {
    let echo = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = echo.local_addr().unwrap().port();
    let echoing = tokio::spawn(async move {
        let (mut socket, _) = echo.accept().await.unwrap();
        let (mut read, mut write) = socket.split();
        let _ = tokio::io::copy(&mut read, &mut write).await;
    });
    let world = World::new();
    let pod = json!({ "metadata": { "name": "cache-0" }, "status": { "phase": "Running" } });
    let objects = json!({ "/api/v1/namespaces/billing/pods/cache-0": [200, pod] });
    let world = world
        .with("KSP_FAKE_API", &js::stringify(&objects))
        .with("KSP_FAKE_PORT", &port.to_string());
    let place = Place {
        pod: Some("cache-0".into()),
        ..place()
    };
    let forwards: Box<dyn Forwards> = Box::new(KubeForwards::new(Arc::new(Ssh::default()), world.env.clone()));
    let opened = forwards
        .open(world.target(), vec![place.clone()], options(&world))
        .await;
    let handle = handle(opened);
    assert_eq!(forwards.health(handle.clone(), place.clone(), None).await, None);
    let mut stream = forwards.stream(handle.socket(), &place);
    stream.write_all(b"ping").await.unwrap();
    let mut got = [0; 4];
    tokio::time::timeout(Duration::from_secs(20), stream.read_exact(&mut got))
        .await
        .expect("in time")
        .unwrap();
    assert_eq!(&got, b"ping");
    drop(stream);
    let pid = handle.pid().expect("a proxy");
    forwards.close(handle.clone()).await;
    until(|| !runs(pid)).await;
    assert_eq!(
        forwards.health(handle, place, None).await.as_deref(),
        Some(reasons::PROXY_GONE)
    );
    echoing.abort();
}

/// A close that the run stops waiting for is finished by the drop, and a second close waits for the first.
#[tokio::test]
async fn a_close_that_is_dropped_half_way_or_asked_twice_still_closes_everything() {
    let long = Duration::from_secs(60);
    let world = World::new().with("KSP_FAKE_IGNORE_TERM", "1");
    let ssh = Arc::new(Ssh::default());
    let tunnelled = world.tunnelled(free_port());
    let own = ForwardOptions {
        own_tunnel: true,
        ..options(&world)
    };
    let opened = handle(open_with(&world, &tunnelled, own, ssh.clone()).await);
    let pid = opened.pid().expect("a pid");
    let given_up = tokio::time::timeout(Duration::from_millis(100), opened.close(long)).await;
    assert!(given_up.is_err(), "the proxy ignores SIGTERM, so the close still waits");
    drop(opened);
    until(|| !runs(pid)).await;
    until(|| ssh.done.lock().unwrap().iter().any(|did| did == "close bastion2")).await;
    assert!(world.sockets().is_empty(), "{:?}", world.sockets());

    let opened = handle(open(&world).await);
    let pid = opened.pid().expect("a pid");
    let limit = Duration::from_millis(1500);
    tokio::join!(opened.close(limit), async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        opened.close(limit).await;
        assert!(ksp_base::session::pid_gone(pid), "the proxy is gone and waited for");
        assert!(world.sockets().is_empty());
    });
}

#[tokio::test]
async fn a_stop_that_comes_while_the_first_answer_is_waited_for_is_said_as_a_stop() {
    let world = World::new();
    let asked = world.at("asked");
    let world = world.with("KSP_FAKE_SILENT", &asked);
    let (send, stop) = watch::channel(false);
    let mut own = options(&world);
    own.stop = stop;
    let target = world.target();
    let (opened, ()) = tokio::join!(open_with(&world, &target, own, Arc::default()), async {
        until(|| fs::metadata(&asked).is_ok()).await;
        send.send_replace(true);
    });
    assert!(opened.handle.is_none());
    assert_eq!(opened.error, "This operation was aborted");
    assert!(world.sockets().is_empty(), "{:?}", world.sockets());
}

/// Private files that give the kubeconfig of the test, and keep what was removed.
struct Recorded(String, Mutex<Vec<String>>);

impl SecretFiles for Recorded {
    fn place<'a>(&'a self, _: PlaceFile<'a>) -> Boxed<'a, Result<String, String>> {
        Box::pin(std::future::ready(Ok(self.0.clone())))
    }
    fn hide(&self, text: &str) -> String {
        text.to_owned()
    }
    fn remove_target(&self, target: &str) -> bool {
        self.1.lock().unwrap().push(target.to_owned());
        true
    }
    fn paths(&self) -> Vec<String> {
        Vec::new()
    }
}

#[tokio::test]
async fn dropping_a_handle_removes_its_private_files() {
    let world = World::new();
    let files = Arc::new(Recorded(world.at("kc.yaml"), Mutex::default()));
    let mut target = world.target();
    target.insert("kubeconfig".into(), "env LAB".into());
    let mut own = options(&world);
    own.keys = Some(Keys {
        files: files.clone(),
        access: Some(Arc::new(Values(None))),
        name: "the tunnel of k8s-dev".into(),
    });
    let handle = handle(open_with(&world, &target, own, Arc::default()).await);
    assert!(files.1.lock().unwrap().is_empty());
    drop(handle);
    assert_eq!(*files.1.lock().unwrap(), ["forward k8s-dev"]);
}
