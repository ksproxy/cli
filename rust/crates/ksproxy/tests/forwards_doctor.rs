//! The cases of `ksproxy doctor` and `ksproxy list` of test/portforwards-start.test.js and
//! test/portforward-cluster-start.test.js, with the program as a process of its own and the JavaScript stand-ins of ssh
//! and of kubectl.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ksp_base::{Env, exec, js};
use serde_json::{Value, json};

const PROGRAM: &str = env!("CARGO_BIN_EXE_ksproxy");
const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../test/fixtures");
const VAR: &str = "PF_CLUSTER_REDIS_PASSWORD";
const HIDDEN: [&str; 8] = [
    "192.0.2.",
    "bastion1",
    "bastion2",
    "web1.example.com",
    "reports.yaml",
    ".svc",
    "billing-db",
    "127.0.0.1:6443",
];

struct World {
    base: String,
    env: Env,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

impl World {
    fn new() -> World {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let base = format!(
            "/tmp/ks-fd-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        );
        let _ = std::fs::remove_dir_all(&base);
        for folder in ["cfg", "home"] {
            std::fs::create_dir_all(format!("{base}/{folder}")).expect("a folder");
        }
        let base = std::fs::canonicalize(&base).expect("a real path");
        let base = base.to_str().expect("UTF-8").to_owned();
        let mut env: Env = std::env::vars().collect();
        env.remove("FORCE_COLOR");
        for (name, value) in [
            ("HOME", format!("{base}/home")),
            ("KSPROXY_CONFIG_DIR", format!("{base}/cfg")),
            ("KSPROXY_STATE_DIR", format!("{base}/st")),
            ("KSPROXY_SSH", format!("{FIXTURES}/fake-ssh.js")),
            ("KSPROXY_KUBECTL", format!("{FIXTURES}/fake-kubectl.js")),
            ("KSPROXY_HEALTH_MS", "200".to_owned()),
            ("KSPROXY_FAKE_SSH_PID_LOG", format!("{base}/pids")),
            ("KSPROXY_FAKE_SSH_LOG", format!("{base}/ssh.log")),
            ("NO_COLOR", "1".to_owned()),
        ] {
            env.insert(name.to_owned(), value);
        }
        World { base, env }
    }

    fn file(&self, name: &str) -> String {
        format!("{}/{name}", self.base)
    }

    fn write(&self, name: &str, text: &str) -> String {
        let file = self.file(name);
        std::fs::write(&file, text).expect("written");
        file
    }

    fn inventory(&self, value: &Value) {
        self.write("cfg/inventory.json", &js::stringify(value));
    }

    fn api(&mut self, api: &Value) {
        let file = self.write("api.json", &js::stringify(api));
        self.env.insert("KSPROXY_FAKE_KUBECTL_API_FILE".into(), file);
    }

    // The exit code and standard output.
    fn run(&self, args: &[&str]) -> (i32, String) {
        let output = exec::command(PROGRAM, &self.env)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .expect("the program runs");
        let out = String::from_utf8_lossy(&output.stdout).into_owned();
        (output.status.code().unwrap_or(-1), out)
    }

    fn no_ssh_left(&self) {
        let pids = std::fs::read_to_string(self.file("pids")).unwrap_or_default();
        for pid in pids.lines().filter_map(|p| p.parse::<i32>().ok()) {
            // SAFETY: signal 0 only asks whether it is there.
            assert!(unsafe { libc::kill(pid, 0) } != 0, "ssh {pid} is left");
        }
    }
}

fn serve(connection: impl Fn(TcpStream) + Send + Clone + 'static) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().expect("an address").port();
    std::thread::spawn(move || {
        for socket in listener.incoming().flatten() {
            let connection = connection.clone();
            std::thread::spawn(move || connection(socket));
        }
    });
    port
}

// A Redis that says yes to each command, and keeps the names of the commands.
fn redis(seen: Arc<Mutex<Vec<String>>>) -> u16 {
    serve(move |socket| {
        let mut read = BufReader::new(socket.try_clone().expect("the socket"));
        let mut socket = socket;
        let mut line = String::new();
        let mut next = |line: &mut String| {
            line.clear();
            read.read_line(line).is_ok_and(|n| n > 0)
        };
        while next(&mut line) {
            let count: usize = js::trim(&line).trim_start_matches('*').parse().unwrap_or(0);
            let mut words = Vec::new();
            for _ in 0..count {
                if !(next(&mut line) && next(&mut line)) {
                    return;
                }
                words.push(js::trim(&line).to_owned());
            }
            let name = words.first().map(|w| js::upper(w)).unwrap_or_default();
            let answer = if name == "PING" { "+PONG\r\n" } else { "+OK\r\n" };
            seen.lock().expect("the list").push(name);
            if socket.write_all(answer.as_bytes()).is_err() {
                return;
            }
        }
    })
}

fn pong() -> u16 {
    serve(|mut socket| {
        let _ = socket.read(&mut [0; 256]);
        let _ = socket.write_all(b"PONG\n");
        while matches!(socket.read(&mut [0; 256]), Ok(1..)) {}
    })
}

fn ports(count: usize) -> Vec<u16> {
    let held: Vec<TcpListener> = (0..count)
        .map(|_| TcpListener::bind("127.0.0.1:0").expect("a port"))
        .collect();
    held.iter()
        .map(|l| l.local_addr().expect("an address").port())
        .collect()
}

fn service_of(api: &mut Value, ns: &str, name: &str, port: u16) {
    let base = format!("/api/v1/namespaces/{ns}");
    let service = json!({"spec": {"selector": {"app": name}, "ports": [{"port": port, "targetPort": port}]}});
    let pod = json!({"metadata": {"name": format!("{name}-0")},
        "status": {"phase": "Running", "conditions": [{"type": "Ready", "status": "True"}]}});
    api["objects"][format!("{base}/services/{name}")] = json!([200, service]);
    api["objects"][format!("{base}/pods?labelSelector=app%3D{name}")] = json!([200, {"items": [pod]}]);
}

// The words of a line of doctor, after its time.
fn words(line: &str) -> Vec<&str> {
    line.split(' ').filter(|w| !w.is_empty()).skip(1).collect()
}

// Has a line with these first words and, after them, a text that begins with this.
fn line(out: &str, first: &[&str], rest: &str) -> bool {
    out.lines()
        .map(words)
        .any(|w| w.len() >= first.len() && w[..first.len()] == *first && w[first.len()..].join(" ").starts_with(rest))
}

// A redis through a cluster; `tunnel` adds its fields to the tunnel of the cluster.
fn cluster_world(tunnel: Option<Value>) -> (World, Arc<Mutex<Vec<String>>>) {
    let mut world = World::new();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kubeconfig = world.write("kube.yaml", "apiVersion: v1\n");
    let ports = ports(2);
    let mut cluster = json!({"name": "k8s-dev", "kubeconfig": kubeconfig, "proxyPort": ports[0],
        "description": "lab cluster", "allow": ["get pods"]});
    if let Some(more) = tunnel {
        let mut own = json!({"host": "tunhost", "localPort": ports[1], "remote": "127.0.0.1:6443"});
        for (key, value) in more.as_object().expect("fields") {
            own[key] = value.clone();
        }
        cluster["tunnel"] = own;
    }
    world.inventory(&json!({
        "kubernetes": [cluster],
        "portforwards": {"kubernetes": [{"name": "cache-k8s", "to": "cache.billing.svc:6379", "target": "k8s-dev"}]},
        "redis": [{"name": "cache", "portforward": "cache-k8s", "passwordEnv": VAR, "allow": ["GET *", "PING"]}],
    }));
    let mut api = json!({"objects": {}, "ports": {"6379": redis(seen.clone())}});
    service_of(&mut api, "billing", "cache", 6379);
    world.api(&api);
    world.env.insert(VAR.into(), "pw-CLU5TER-7f2e-unmistakable".into());
    (world, seen)
}

#[test]
fn doctor_of_a_target_through_a_cluster_opens_only_the_proxy_of_the_forwards_and_passes() {
    let (world, seen) = cluster_world(None);
    let (code, out) = world.run(&["doctor", "--redis", "cache"]);
    assert_eq!(code, 0, "{out}");
    assert!(line(&out, &["rds", "cache", "OK"], ""), "{out}");
    assert_eq!(seen.lock().unwrap().last().map(String::as_str), Some("PING"));
}

#[test]
fn doctor_of_a_target_through_a_cluster_with_a_tunnel_opens_that_tunnel_too_and_says_when_it_cannot() {
    let (world, _) = cluster_world(Some(json!({})));
    let (code, out) = world.run(&["doctor", "--redis", "cache"]);
    assert_eq!(code, 0, "{out}");
    let log = std::fs::read_to_string(world.file("ssh.log")).expect("the log of ssh");
    let masters: Vec<Value> = log
        .lines()
        .filter_map(|l| js::parse(l).ok())
        .filter(|argv| argv.as_array().is_some_and(|a| a.iter().any(|w| w == "-M")))
        .collect();
    assert_eq!(masters.len(), 1, "{log}");
    assert!(masters[0].as_array().expect("words").iter().any(|w| w == "-L"));

    let (gone, _) = cluster_world(Some(json!({"identityFile": "/tmp/ks-fd-no-such-key"})));
    let (code, out) = gone.run(&["doctor", "--redis", "cache"]);
    assert_eq!(code, 1, "{out}");
    let why = "the forwards of k8s-dev: ssh tunnel: identity file not found: ";
    assert!(line(&out, &["rds", "cache", "FAIL"], why), "{out}");
}

// The inventory of the four forms of a port forward.
fn forward_world(new_cluster_only: bool) -> World {
    let mut world = World::new();
    let kubeconfig = world.write("kube.yaml", "apiVersion: v1\n");
    let reports = world.write("reports.yaml", "apiVersion: v1\n");
    let ports = ports(7);
    let tunnel = json!({"host": "bastion2.example.com", "localPort": ports[5], "remote": "127.0.0.1:6443"});
    let new = |name: &str, port: u16| {
        json!({"name": name, "kubeconfig": reports, "tunnel": tunnel,
            "to": format!("{name}.reports.svc:8080"), "localPort": port})
    };
    let mut described = new("reports", ports[3]);
    described["description"] = json!("the reports page");
    let inventory = if new_cluster_only {
        // A project with port forwards only: the -M of the tunnel is the only ssh that doctor starts.
        json!({"portforwards": {"kubernetes": [new("reports", ports[3])]}})
    } else {
        json!({
            "ssh": [{"name": "web1", "host": "web1.example.com", "description": "web box", "allow": ["uptime"]}],
            "kubernetes": [{"name": "k8s-dev", "kubeconfig": kubeconfig, "proxyPort": ports[6],
                "description": "dev cluster", "allow": ["get pods"]}],
            "portforwards": {
                "ssh": [
                    {"name": "cache-route", "target": "web1", "to": "192.0.2.30:6379", "localPort": ports[0],
                        "description": "the cache"},
                    {"name": "orders", "host": "bastion1.example.com", "to": "192.0.2.20:5432", "localPort": ports[1]},
                ],
                "kubernetes": [
                    {"name": "billing", "target": "k8s-dev", "to": "billing-db.billing.svc:5432", "localPort": ports[2]},
                    described,
                    new("reports-api", ports[4]),
                ],
            },
        })
    };
    world.inventory(&inventory);
    let service = pong();
    let mut api = json!({"objects": {}, "ports": {"5432": service, "8080": service}});
    service_of(&mut api, "billing", "billing-db", 5432);
    service_of(&mut api, "reports", "reports", 8080);
    service_of(&mut api, "reports", "reports-api", 8080);
    world.api(&api);
    world
        .env
        .insert("KSPROXY_FAKE_SSH_STREAM_PORT".into(), service.to_string());
    world
}

fn hidden_from(text: &str) {
    for part in HIDDEN {
        assert!(!text.contains(part), "{part} in {text}");
    }
}

#[test]
fn ctrl_c_while_doctor_opens_a_new_cluster_of_a_port_forward_leaves_nothing() {
    let mut world = forward_world(true);
    let wait = world.write("master-wait", "");
    world.env.insert("KSPROXY_FAKE_SSH_MASTER_WAIT".into(), wait.clone());
    let child = exec::command(PROGRAM, &world.env)
        .arg("doctor")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the program runs");
    let started = Instant::now();
    while std::fs::read_to_string(world.file("pids")).map_or(true, |p| js::trim(&p).is_empty()) {
        assert!(started.elapsed() < Duration::from_secs(60), "the ssh of the tunnel");
        std::thread::sleep(Duration::from_millis(10));
    }
    // SAFETY: a signal to the program that this test started and still holds.
    unsafe { libc::kill(child.id() as i32, libc::SIGINT) };
    std::fs::remove_file(&wait).ok();
    let output = child.wait_with_output().expect("it ends");
    let out = String::from_utf8_lossy(&output.stdout).into_owned();
    assert_eq!(output.status.code(), Some(1), "{out}");
    assert!(
        !line(&out, &["fwd", "reports", "OK"], "") && !line(&out, &["fwd", "reports", "FAIL"], ""),
        "{out}"
    );
    assert!(line(&out, &["--", "doctor", "FAIL"], "stopped: Ctrl-C"), "{out}");
    assert!(out.ends_with("\n0 of 0 targets OK; 0 of 1 port forwards OK\n"), "{out}");
    hidden_from(&out);
    world.no_ssh_left();
}

#[test]
fn doctor_tests_each_new_server_and_cluster_and_list_names_them_with_their_description() {
    let world = forward_world(false);
    let (code, out) = world.run(&["doctor"]);
    assert_eq!(code, 0, "{out}");
    assert!(line(&out, &["fwd", "orders", "OK"], "connected"), "{out}");
    assert!(line(&out, &["fwd", "reports", "OK"], "server v1.31.2"), "{out}");
    assert!(line(&out, &["fwd", "reports-api", "OK"], "server v1.31.2"), "{out}");
    assert!(out.ends_with("\n2 of 2 targets OK; 3 of 3 port forwards OK\n"), "{out}");
    // One that goes through a target is tested with that target.
    let of_a_target = |w: Vec<&str>| w.len() > 1 && w[0] == "fwd" && ["cache-route", "billing"].contains(&w[1]);
    assert!(!out.lines().map(words).any(of_a_target), "{out}");
    hidden_from(&out);
    // A new cluster that does not answer: FAIL with the reason, never the kubeconfig.
    std::fs::remove_file(world.file("reports.yaml")).expect("removed");
    let (code, out) = world.run(&["doctor"]);
    assert_eq!(code, 1, "{out}");
    let why = "the forwards of reports: its kubeconfig file is not found";
    assert!(line(&out, &["fwd", "reports", "FAIL"], why), "{out}");
    assert!(out.ends_with("\n2 of 2 targets OK; 1 of 3 port forwards OK\n"), "{out}");
    hidden_from(&out);
    // A kind flag tests the targets only.
    let (_, out) = world.run(&["doctor", "--ssh", "web1"]);
    assert!(!out.lines().map(words).any(|w| w.first() == Some(&"fwd")), "{out}");
    assert!(out.ends_with("\n1 of 1 targets OK\n"), "{out}");

    let (code, out) = world.run(&["list"]);
    assert_eq!(code, 0, "{out}");
    let list = "  portforwards\n    cache-route - the cache\n    orders\n    billing\n    reports - the reports page\n    reports-api\n";
    assert!(out.contains(list), "{out}");
    hidden_from(&out);
    world.no_ssh_left();
}
