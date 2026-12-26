//! `ksproxy portforward` beside a running `ksproxy start`, and after one that was killed, all of them the built program:
//! the "Root" cases of test/portforward-cli.test.js. The ssh is the stand-in of the part ssh; the kubectl is this test
//! program (`fake_kubectl`), which serves the stand-in API of the part kube on the socket of the proxy.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

#[path = "../../kube/tests/common/api.rs"]
mod api;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::fd::{FromRawFd, OwnedFd};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ksp_base::{Env, exec, js, started};
use serde_json::json;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

#[path = "../../start/tests/support/ports.rs"]
mod pick;

use pick::free_port;

const PROGRAM: &str = env!("CARGO_BIN_EXE_ksproxy");
const FAKE_SSH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../ssh/tests/common/fake-ssh.sh");

// The variables of the stand-in kubectl: this program, and the port of the service behind each pod.
const EXE: &str = "KSPROXY_TEST_KUBECTL";
const SERVICE: &str = "KSPROXY_TEST_SERVICE";
// A credential that the inventory names: no program gets it.
const CREDENTIAL: &str = "PFC_CACHE_PASSWORD";
const SECRET: &str = "a-made-up-password-of-the-cache";

fn pod(name: &str) -> serde_json::Value {
    json!({"metadata": {"name": name},
        "status": {"phase": "Running", "conditions": [{"type": "Ready", "status": "True"}]}})
}

// Each service has one ready pod, whose port 8080 is the service of the test.
fn objects(service: u16) -> api::Objects {
    let mut objects = api::Objects::default().with("/version", 200, json!({"gitVersion": "v1.31.2"}));
    for name in ["reports", "reports-api"] {
        let spec = json!({"spec": {"selector": {"app": name}, "ports": [{"port": 8080, "targetPort": 8080}]}});
        objects = objects
            .with(&format!("/api/v1/namespaces/reports/services/{name}"), 200, spec)
            .with(
                &format!("/api/v1/namespaces/reports/pods?labelSelector=app%3D{name}"),
                200,
                json!({"items": [pod(&format!("{name}-0"))]}),
            );
    }
    objects.ports.insert(8080, service);
    objects
}

/// Not a test: the program that the stand-in `kubectl` of a world runs, `kubectl proxy --unix-socket=`.
#[test]
fn fake_kubectl() {
    if std::env::var_os(EXE).is_none() {
        return;
    }
    let args: Vec<String> = std::env::args().skip_while(|word| word != "--").skip(1).collect();
    let value = |name: &str| {
        args.iter()
            .find_map(|word| word.strip_prefix(&format!("--{name}=")).map(str::to_owned))
    };
    let socket = value("unix-socket").expect("a socket");
    let mut objects = objects(std::env::var(SERVICE).unwrap().parse().unwrap());
    objects.accept = value("accept-paths").map(|list| list.split(',').map(str::to_owned).collect());
    objects.reject = value("reject-methods");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        std::fs::remove_file(&socket).ok();
        let _api = api::serve(&socket, objects, "forward");
        // It ends by itself when nobody ends it.
        tokio::time::sleep(Duration::from_secs(600)).await;
    });
}

// A service that answers each connection.
fn service() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            std::thread::spawn(move || {
                let mut asked = [0_u8; 16];
                if stream.read(&mut asked).is_ok_and(|read| read > 0) {
                    stream.write_all(b"PONG\n").ok();
                }
            });
        }
    });
    port
}

fn ping(port: u16) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    stream.write_all(b"PING\n").unwrap();
    let mut answer = [0_u8; 5];
    stream.read_exact(&mut answer).unwrap();
    String::from_utf8_lossy(&answer).into_owned()
}

// The ports reports and reports-api of one new cluster behind a new ssh server.
struct World {
    folder: String,
    env: Env,
    reports: u16,
    api: u16,
}

impl World {
    fn new(name: &str) -> World {
        let folder = format!("/tmp/krp-{}-{name}", tmp_names::tag());
        std::fs::remove_dir_all(&folder).ok();
        std::fs::create_dir_all(format!("{folder}/config")).unwrap();
        let folder = std::fs::canonicalize(&folder).unwrap().to_str().unwrap().to_owned();
        let (reports, api, tunnel) = (free_port(), free_port(), free_port());
        let forward = |name: &str, local: u16| {
            json!({"name": name, "kubeconfig": format!("{folder}/reports.yaml"),
                "tunnel": {"host": "bastion2.example.com", "localPort": tunnel, "remote": "127.0.0.1:6443"},
                "to": format!("{name}.reports.svc:8080"), "localPort": local})
        };
        let inventory = json!({
            "redis": [{"name": "cache", "host": "192.0.2.31", "port": 6379, "passwordEnv": CREDENTIAL,
                "allow": ["PING"]}],
            "portforwards": {"kubernetes": [forward("reports", reports), forward("reports-api", api)]},
        });
        std::fs::write(format!("{folder}/reports.yaml"), "apiVersion: v1\n").unwrap();
        std::fs::write(format!("{folder}/config/inventory.json"), js::stringify(&inventory)).unwrap();
        let script = |name: &str, text: String| {
            let file = format!("{folder}/{name}");
            started::spawn_alone(|| {
                use std::os::unix::fs::PermissionsExt;
                std::fs::write(&file, text).unwrap();
                std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
            });
            file
        };
        std::fs::copy(FAKE_SSH, format!("{folder}/fake-ssh.sh")).unwrap();
        // The environment of each ssh is kept, then the stand-in runs.
        let ssh = script(
            "ssh",
            format!("#!/bin/sh\nenv >>{folder}/ssh-env.log\nexec /bin/sh {folder}/fake-ssh.sh \"$@\"\n"),
        );
        let kubectl = script(
            "kubectl",
            format!("#!/bin/sh\nexec \"${EXE}\" --quiet --exact fake_kubectl --nocapture -- \"$@\"\n"),
        );
        let program = std::env::current_exe().unwrap().to_str().unwrap().to_owned();
        let env = [
            ("HOME", folder.clone()),
            ("KSPROXY_CONFIG_DIR", format!("{folder}/config")),
            ("KSPROXY_STATE_DIR", format!("{folder}/state")),
            ("PATH", "/usr/bin:/bin".to_owned()),
            ("NO_COLOR", "1".to_owned()),
            ("KSPROXY_SSH", ssh),
            ("KSPROXY_KUBECTL", kubectl),
            ("KSPROXY_HEALTH_MS", "200".to_owned()),
            ("KSPROXY_FAKE_LOG", format!("{folder}/ssh.log")),
            (CREDENTIAL, SECRET.to_owned()),
            (SERVICE, service().to_string()),
            (EXE, program),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect();
        World {
            folder,
            env,
            reports,
            api,
        }
    }

    fn at(&self, name: &str) -> String {
        format!("{}/{name}", self.folder)
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.at(name)).unwrap_or_default()
    }

    // The temporary folders of portforward in the state folder.
    fn folders(&self) -> Vec<String> {
        let entries = std::fs::read_dir(self.at("state")).into_iter().flatten();
        let names = entries.map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned());
        names.filter(|name| name.starts_with("f-")).collect()
    }

    // The opens and closes of ports in the log.
    fn port_entries(&self) -> Vec<String> {
        let log = self.read("state/logs/audit.log");
        let entries = log.lines().map(|line| js::parse(line).unwrap());
        entries
            .filter_map(|entry| {
                let event = entry["event"].as_str()?.to_owned();
                let ours = ["portforward_open", "portforward_close"].contains(&event.as_str());
                ours.then(|| format!("{event} {}", entry["port"].as_str().unwrap_or_default()))
            })
            .collect()
    }
}

impl Drop for World {
    // A proxy that a failed test left ends by its pid file.
    fn drop(&mut self) {
        for folder in self.folders() {
            for name in ["reports", "reports-api"] {
                let record = self.read(&format!("state/{folder}/s/fwd-{name}.pid"));
                if let Some(pid) = js::parse(&record).ok().and_then(|record| record["pid"].as_i64())
                    && let Ok(pid) = libc::pid_t::try_from(pid)
                    && alive(pid)
                {
                    // SAFETY: the signal goes to a proxy that this test started.
                    #[allow(unsafe_code)]
                    let _ = unsafe { libc::kill(pid, libc::SIGKILL) };
                }
            }
        }
        std::fs::remove_dir_all(&self.folder).ok();
    }
}

fn alive(pid: libc::pid_t) -> bool {
    // SAFETY: signal 0 sends nothing and only asks whether the process is there.
    #[allow(unsafe_code)]
    let there = unsafe { libc::kill(pid, 0) } == 0;
    there
        && !std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .is_ok_and(|stat| stat.rsplit_once(") ").is_some_and(|(_, rest)| rest.starts_with('Z')))
}

// A terminal for standard input: its two ends.
fn pty() -> (OwnedFd, OwnedFd) {
    let (mut own, mut other) = (0, 0);
    let null = std::ptr::null_mut();
    // SAFETY: openpty writes the two descriptors, and takes null for a name, modes and a size.
    #[allow(unsafe_code)]
    let failed = unsafe { libc::openpty(&raw mut own, &raw mut other, null, null.cast(), null.cast()) };
    assert_eq!(failed, 0, "a terminal");
    for fd in [own, other] {
        // SAFETY: fcntl sets a flag of a descriptor that this test just got: no other program inherits it.
        #[allow(unsafe_code)]
        let _ = unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
    }
    // SAFETY: both are new descriptors that nothing else owns.
    #[allow(unsafe_code)]
    unsafe {
        (OwnedFd::from_raw_fd(own), OwnedFd::from_raw_fd(other))
    }
}

struct Running {
    child: Child,
    out: Arc<Mutex<String>>,
    err: Arc<Mutex<String>>,
    _terminal: OwnedFd,
}

fn keep(stream: impl tokio::io::AsyncRead + Send + Unpin + 'static) -> Arc<Mutex<String>> {
    let kept: Arc<Mutex<String>> = Arc::default();
    let into = kept.clone();
    tokio::spawn(async move {
        let mut lines = BufReader::new(stream).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let mut text = into.lock().unwrap();
            text.push_str(&line);
            text.push('\n');
        }
    });
    kept
}

impl Running {
    fn new(world: &World, args: &[&str]) -> Running {
        let (screen, side) = pty();
        let mut command = Command::from(exec::command(PROGRAM, &world.env));
        command
            .args(args)
            .stdin(Stdio::from(side))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = started::spawn_alone(|| command.spawn()).unwrap();
        let out = keep(child.stdout.take().unwrap());
        let err = keep(child.stderr.take().unwrap());
        Running {
            child,
            out,
            err,
            _terminal: screen,
        }
    }

    fn out(&self) -> String {
        self.out.lock().unwrap().clone()
    }

    fn err(&self) -> String {
        self.err.lock().unwrap().clone()
    }

    async fn says(&mut self, what: &str) {
        for _ in 0..3000 {
            if self.out().contains(what) {
                return;
            }
            let ended = self.child.try_wait().unwrap();
            assert!(ended.is_none(), "it ended: {}{}", self.out(), self.err());
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("never {what:?}: {}{}", self.out(), self.err());
    }

    async fn code(&mut self) -> Option<i32> {
        let ended = tokio::time::timeout(Duration::from_secs(30), self.child.wait()).await;
        let code = ended.expect("it does not end").unwrap().code();
        // The readers take what is left.
        tokio::time::sleep(Duration::from_millis(100)).await;
        code
    }

    async fn stop(&mut self) -> Option<i32> {
        let pid = libc::pid_t::try_from(self.child.id().unwrap()).unwrap();
        // SAFETY: the signal goes to the child of this test, which has not been waited for.
        #[allow(unsafe_code)]
        let sent = unsafe { libc::kill(pid, libc::SIGINT) };
        assert_eq!(sent, 0);
        self.code().await
    }
}

// Whether a row of the table says this of the port.
fn row(text: &str, status: &str, name: &str, detail: &str) -> bool {
    text.lines().any(|line| {
        let words: Vec<&str> = js::split_space(line).into_iter().filter(|w| !w.is_empty()).collect();
        words.windows(3).any(|found| found == ["fwd", status, name]) && line.ends_with(detail)
    })
}

const LEAVE: &str = "Leave this running";

#[tokio::test(flavor = "multi_thread")]
async fn beside_a_start_a_port_that_the_start_holds_is_skipped_and_the_start_sees_no_change() {
    let world = World::new("beside");
    let mut start = Running::new(&world, &["start", "--portforward", "reports"]);
    start.says(LEAVE).await;
    let session = world.read("state/session/session.json");
    assert!(!session.is_empty());
    let mut run = Running::new(&world, &["portforward", "reports", "reports-api"]);
    run.says(LEAVE).await;
    let taken = format!("port {} could not be opened: EADDRINUSE", world.reports);
    assert!(row(&run.err(), "SKIPPED", "reports", &taken), "{}", run.err());
    assert!(row(&run.err(), "UP", "reports-api", ""), "{}", run.err());
    assert_eq!(ping(world.api), "PONG\n");
    assert_eq!(world.read("state/session/session.json"), session);
    assert_eq!(run.stop().await, Some(0));
    // Alone, a port that the start holds: nothing could be opened.
    let mut alone = Running::new(&world, &["portforward", "reports"]);
    assert_eq!(alone.code().await, Some(1));
    assert!(row(&alone.err(), "SKIPPED", "reports", &taken), "{}", alone.err());
    assert!(alone.err().ends_with("nothing could be opened\n"), "{}", alone.err());
    assert_eq!(alone.out(), "");
    assert_eq!(world.read("state/session/session.json"), session);
    assert_eq!(ping(world.reports), "PONG\n", "the port of the start still answers");
    assert_eq!(start.stop().await, Some(0));
    assert_eq!(world.folders(), Vec::<String>::new());
    assert!(!world.read("ssh-env.log").contains(SECRET));
}

#[tokio::test(flavor = "multi_thread")]
async fn what_a_killed_run_left_the_next_run_cleans_up_and_opens_the_same_port() {
    let world = World::new("killed");
    let mut killed = Running::new(&world, &["portforward", "reports"]);
    killed.says(LEAVE).await;
    let folders = world.folders();
    let [folder] = folders.as_slice() else {
        panic!("one folder: {folders:?}");
    };
    let record = js::parse(&world.read(&format!("state/{folder}/s/fwd-reports.pid"))).unwrap();
    let proxy = libc::pid_t::try_from(record["pid"].as_i64().unwrap()).unwrap();
    killed.child.kill().await.unwrap();
    // It left its folder and its proxy.
    assert_eq!(world.folders(), folders);
    assert!(alive(proxy));
    let mut run = Running::new(&world, &["portforward", "reports"]);
    run.says(LEAVE).await;
    let err = run.err();
    assert!(
        err.starts_with("closed 1 proxy process(es) left by an earlier run\n")
            || err
                .lines()
                .next()
                .is_some_and(|line| line.contains("an earlier run left")),
        "{err}"
    );
    assert!(row(&err, "UP", "reports", ""), "{err}");
    for _ in 0..1000 {
        if !alive(proxy) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(!alive(proxy), "the proxy that the killed run left stays");
    assert!(!world.folders().contains(folder));
    assert_eq!(ping(world.reports), "PONG\n");
    assert_eq!(run.stop().await, Some(0));
    assert_eq!(world.folders(), Vec::<String>::new());
    // Its open is in the log, with no close; the next run has both.
    assert_eq!(
        world.port_entries(),
        [
            "portforward_open reports",
            "portforward_open reports",
            "portforward_close reports"
        ]
    );
    assert!(world.read("ssh.log").lines().any(|line| line.contains("|-O|exit|")));
    assert!(!world.read("ssh-env.log").contains(SECRET));
}

const PASSWORD: &str = "made-up horse 7";

#[tokio::test(flavor = "multi_thread")]
async fn a_saved_ssh_password_of_a_port_is_given_to_ssh_by_the_program_itself() {
    let mut world = World::new("password");
    let port = world.reports;
    let inventory = json!({"portforwards": {"ssh": [{"name": "orders", "host": "bastion1.example.com",
        "to": "192.0.2.20:5432", "localPort": port,
        "credentials": {"password": {"from": "env", "key": "ORDERS_PASSWORD"}}}]}});
    std::fs::write(world.at("config/inventory.json"), js::stringify(&inventory)).unwrap();
    std::fs::write(world.at("ask"), "password\n").unwrap();
    for (key, value) in [
        ("KSPROXY_FAKE_PASSWORD", PASSWORD.to_owned()),
        ("KSPROXY_FAKE_ASKLOG", world.at("asked")),
        ("ORDERS_PASSWORD", PASSWORD.to_owned()),
    ] {
        world.env.insert(key.to_owned(), value);
    }
    let mut run = Running::new(&world, &["portforward", "--all"]);
    run.says(LEAVE).await;
    assert!(row(&run.err(), "UP", "orders", ""), "{}", run.err());
    let asked = world.read("asked");
    assert!(
        asked.contains(" right alice@bastion1.example.com's password: "),
        "{asked}"
    );
    assert_eq!(run.stop().await, Some(0));
    assert!(!run.err().contains(PASSWORD) && !run.out().contains(PASSWORD));
    assert_eq!(world.folders(), Vec::<String>::new());
}
