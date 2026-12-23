//! test/reconnect-kinds.test.js, the cases of a kubernetes cluster behind a jump host, through start itself, with the
//! JavaScript stand-ins of ssh (whose connection is a process that listens) and of kubectl.

#[path = "support/fake.rs"]
mod fake;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/term.rs"]
mod term;

use std::net::TcpListener;

use ksp_base::{Env, js};
use ksp_start::start::StartOptions;
use ksp_wire::control::{Asked, Message, ask_control};
use serde_json::{Value, json};
use session::World;
use term::{Term, env_of, launch, plain};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../test/fixtures");

fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only asks whether the process is there.
    unsafe { libc::kill(pid, 0) == 0 }
}

// The ssh connection is no child of this process: a killed one is there until the reaper of the system takes it.
fn ends(pid: i32) -> bool {
    let started = std::time::Instant::now();
    while alive(pid) && started.elapsed() < std::time::Duration::from_secs(10) {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    !alive(pid)
}

fn free(port: u16) -> bool {
    TcpListener::bind(("127.0.0.1", port)).is_ok()
}

// The pids that a test has seen, ended at its end.
#[derive(Default)]
struct Seen(std::cell::RefCell<Vec<i32>>);

impl Drop for Seen {
    fn drop(&mut self) {
        for pid in self.0.borrow().iter() {
            // SAFETY: a process of the stand-in ssh that this test started.
            unsafe { libc::kill(*pid, libc::SIGKILL) };
        }
    }
}

struct Made {
    world: World,
    env: Env,
    proxy_port: u16,
    local_port: u16,
    seen: Seen,
}

impl Made {
    fn new(options: Value, extra: &[(&str, &str)]) -> Made {
        let mut world = World::new(&json!({}));
        let kubeconfig = world.folder.at("kube.yaml");
        std::fs::write(&kubeconfig, "apiVersion: v1\n").expect("written");
        let held = [(); 2].map(|()| TcpListener::bind("127.0.0.1:0").expect("a port"));
        let [proxy_port, local_port] = held.each_ref().map(|l| l.local_addr().expect("its address").port());
        drop(held);
        let mut tunnel = json!({"host": "tunhost", "localPort": local_port, "remote": "127.0.0.1:6443"});
        if options.is_array() {
            tunnel["options"] = options;
        }
        let inventory = json!({"kubernetes": [{"name": "lab", "kubeconfig": kubeconfig, "proxyPort": proxy_port,
            "description": "lab cluster", "allow": ["get ..."], "tunnel": tunnel}]});
        std::fs::write(world.folder.at("c/inventory.json"), js::stringify(&inventory)).expect("written");
        for (name, value) in [
            ("KSPROXY_SSH", format!("{FIXTURES}/fake-ssh.js")),
            ("KSPROXY_KUBECTL", format!("{FIXTURES}/fake-kubectl.js")),
            ("KSPROXY_FAKE_SSH_MASTER_PROCESS", "1".to_owned()),
        ] {
            world.env.insert(name.to_owned(), value);
        }
        let env = env_of(&world, extra);
        Made {
            world,
            env,
            proxy_port,
            local_port,
            seen: Seen::default(),
        }
    }

    async fn begin(&self) -> Term {
        let all = StartOptions {
            all: true,
            ..StartOptions::default()
        };
        let term = launch(&self.env, all, plain(), |_, _| {});
        term.shows("Leave this running").await;
        let socket = self.world.state("s/ctl-sock");
        term.until("the control socket", |_| {
            std::os::unix::net::UnixStream::connect(&socket).is_ok()
        })
        .await;
        term
    }

    async fn reconnect(&self) -> (Vec<Message>, Asked) {
        let mut messages = Vec::new();
        let result = ask_control(&self.world.state("s/ctl-sock"), "lab", |message| {
            if !matches!(message, Message::End(_)) {
                messages.push(message);
            }
            true
        })
        .await;
        (messages, result)
    }

    fn record(&self) -> Value {
        self.world.session().expect("a session")["targets"][0].clone()
    }

    // The pid of the ssh connection of lab, from its socket file.
    fn master(&self) -> i32 {
        let socket = js::to_text(&self.record()["tunnel"]["socket"]);
        let pid = std::fs::read_to_string(&socket).expect("the socket file");
        let pid = js::trim(&pid).parse().expect("a pid");
        self.seen.0.borrow_mut().push(pid);
        pid
    }

    fn proxy(&self) -> i32 {
        let text = std::fs::read_to_string(self.world.state("s/kube-lab.pid")).expect("the pid file");
        let pid = js::parse(&text).expect("JSON")["pid"].as_i64().expect("a pid");
        pid as i32
    }

    fn sockets(&self) -> Vec<String> {
        let entries = std::fs::read_dir(self.world.state("s")).into_iter().flatten().flatten();
        entries.map(|e| e.file_name().to_string_lossy().into_owned()).collect()
    }

    // Each line of a log of the stand-in ssh.
    fn entries(&self, name: &str) -> Vec<Value> {
        let text = std::fs::read_to_string(self.world.folder.at(name)).unwrap_or_default();
        text.lines().filter_map(|line| js::parse(line).ok()).collect()
    }
}

fn words(argv: &Value) -> Vec<String> {
    argv.as_array().expect("words").iter().map(js::to_text).collect()
}

fn up() -> (Vec<Message>, Asked) {
    (vec![Message::Line("kube lab UP".into())], Asked::End(true))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reconnect_closes_its_own_ssh_connection_so_that_its_local_port_is_free_for_the_new_one() {
    let mut made = Made::new(Value::Null, &[("KSPROXY_FAKE_SSH_FORWARD", "1")]);
    let log = made.world.folder.at("jump.log");
    made.env.insert("KSPROXY_FAKE_SSH_LOG".into(), log);
    let run = made.begin().await;
    let (first_proxy, first_master) = (made.proxy(), made.master());
    assert!(!free(made.local_port), "the ssh connection listens on the local port");
    let config = std::fs::read_to_string(made.world.state("session/kubeconfig")).expect("a kubeconfig");
    let before = made.record();
    assert_eq!(made.reconnect().await, up());
    let (second_proxy, second_master) = (made.proxy(), made.master());
    assert!(second_master != first_master && alive(second_master));
    assert!(ends(first_master) && !alive(first_proxy));
    // The order of the ssh commands of the connection: the exit of the old one, then the exit and -M of the open.
    let commands: Vec<String> = made
        .entries("jump.log")
        .iter()
        .map(|argv| {
            let words = words(argv);
            match words.iter().position(|w| w == "-O") {
                _ if words.iter().any(|w| w == "-M") => "master".to_owned(),
                Some(at) => words[at + 1].clone(),
                None => words.join(" "),
            }
        })
        .collect();
    assert_eq!(commands, ["exit", "master", "check", "exit", "exit", "master", "check"]);
    let after = made.record();
    assert_eq!(after["proxyPort"], made.proxy_port);
    assert_eq!(after["tunnel"]["host"], before["tunnel"]["host"]);
    assert_eq!(after["tunnel"]["socket"], before["tunnel"]["socket"]);
    assert_eq!(
        std::fs::read_to_string(made.world.state("session/kubeconfig")).expect("a kubeconfig"),
        config
    );
    assert_eq!(run.stop().await.0, Ok(0));
    assert!(ends(second_master) && !alive(second_proxy));
    assert!(free(made.local_port) && free(made.proxy_port));
    assert_eq!(made.sockets(), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_during_the_ssh_of_a_reconnect_ends_that_ssh_at_once() {
    let mut made = Made::new(Value::Null, &[]);
    let wait = made.world.folder.at("master-wait");
    made.env.insert("KSPROXY_FAKE_SSH_MASTER_WAIT".into(), wait.clone());
    made.env
        .insert("KSPROXY_FAKE_SSH_PID_LOG".into(), made.world.folder.at("pids"));
    let run = made.begin().await;
    let pid_of_record = |made: &Made| {
        let socket = js::to_text(&made.record()["tunnel"]["socket"]);
        std::fs::read_to_string(socket)
            .ok()
            .and_then(|p| js::trim(&p).parse::<i32>().ok())
    };
    // Without a `-L` of the stand-in the socket file is empty: then there is no process of the first connection.
    let first = pid_of_record(&made);
    let first_proxy = made.proxy();
    let pids_before = made.world.folder.pids().len();
    std::fs::write(&wait, "").expect("written");
    let pending = made.reconnect();
    let stop = async {
        run.until("the -M of the reconnect", |_| {
            made.world.folder.pids().len() > pids_before
        })
        .await;
        let held = *made.world.folder.pids().last().expect("a pid");
        made.seen.0.borrow_mut().push(held);
        let from = std::time::Instant::now();
        let ended = run.stop().await;
        // The stand-in waits until its file goes: an end within the time of `ended` is the stop's own.
        assert!(!alive(held), "the -M is gone when start returns");
        (ended, from.elapsed())
    };
    let (asked, ((code, _, err), took)) = tokio::join!(pending, stop);
    std::fs::remove_file(&wait).ok();
    assert_eq!(code, Ok(0), "{took:?}");
    assert_eq!(asked, (Vec::new(), Asked::Closed));
    assert!(first.is_none_or(ends) && !alive(first_proxy));
    assert_eq!(made.sockets(), Vec::<String>::new());
    // The open that the stop ended failed: no line and no audit entry of it after CLOSING.
    let after = &err[err.find("CLOSING").expect("CLOSING")..];
    assert!(!after.lines().any(|l| l.split(' ').any(|w| w == "lab")), "{after}");
    let log = made.world.log();
    let closing = log
        .iter()
        .position(|e| e["event"] == "session_closing")
        .expect("closing");
    assert!(!log[closing..].iter().any(|e| e["target"] == "lab"), "{log:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_ssh_of_a_reconnect_cannot_ask_a_question_and_that_of_the_begin_of_start_is_as_before() {
    let mut made = Made::new(
        json!(["Port=2222", "ProxyJump=hop1.example.com"]),
        &[("KSPROXY_FAKE_SSH_FORWARD", "1")],
    );
    made.env
        .insert("KSPROXY_FAKE_SSH_ENV_LOG".into(), made.world.folder.at("env.log"));
    let masters = |made: &Made| -> Vec<(Vec<String>, [Option<String>; 2])> {
        let entries = made.entries("env.log");
        let found = entries.iter().map(|e| {
            let asks = ["SSH_ASKPASS", "SSH_ASKPASS_REQUIRE"].map(|k| e["env"].get(k).map(js::to_text));
            (words(&e["argv"]), asks)
        });
        found.filter(|(argv, _)| argv.iter().any(|w| w == "-M")).collect()
    };
    let run = made.begin().await;
    made.master();
    let (first, asks) = masters(&made).remove(0);
    assert!(!first.iter().any(|w| w == "BatchMode=yes"), "{first:?}");
    assert_eq!(
        asks,
        ["SSH_ASKPASS", "SSH_ASKPASS_REQUIRE"].map(|k| made.env.get(k).cloned())
    );
    assert_eq!(made.reconnect().await, up());
    made.master();
    let (again, asks) = masters(&made).remove(1);
    let mut expected = first[..3].to_vec();
    expected.extend(["-o".to_owned(), "BatchMode=yes".to_owned()]);
    expected.extend_from_slice(&first[3..]);
    assert_eq!(again, expected);
    let at = |word: &str| again.iter().position(|w| w == word).expect(word);
    assert!(at("BatchMode=yes") < at("Port=2222"));
    assert_eq!(asks, [Some("/usr/bin/false".to_owned()), Some("force".to_owned())]);
    assert_eq!(run.stop().await.0, Ok(0));
}
