//! test/reconnect-tunnel.test.js: two service targets, s1 and s2, of the stand-in kind tvs behind bastion1 share one
//! ssh connection to it. A reconnect of one never closes that connection while it answers, and opens it again, once,
//! when it does not. Each case runs a whole start with the fake ssh, whose shared connections are processes of their
//! own, so that a test sees which one runs.
//!
//! Not here: "the log reader gives nothing for a log that is made but still empty", a case of a helper of the
//! JavaScript file.

#[path = "support/fake.rs"]
mod fake;
#[path = "reconnect_support/mod.rs"]
mod reconnect_support;
#[path = "support/relay.rs"]
mod relay;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/tunnelled.rs"]
mod tunnelled;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ksp_base::traits::Kinds;
use ksp_base::{Env, js, paths};
use ksp_start::signals::Signal;
use ksp_start::start::Host;
use ksp_wire::control::Asked;
use serde_json::{Value, json};

use reconnect_support::tvs::Tvs;
use reconnect_support::{Said, audit_of, begin, control, line, logged, ready_all, session_of, until};
use session::{Running, World};
use tunnelled::Service;

#[test]
fn relay_process() {
    relay::relay();
}

struct Shape {
    /// ssh web1 too.
    ssh: bool,
    /// More fields of the tunnel of s1 and s2.
    route: Value,
    /// More fields of ssh web1.
    target: Value,
    /// The token of s1 comes from a command that waits while the file `command-wait` is there.
    command: bool,
}

impl Default for Shape {
    fn default() -> Shape {
        Shape {
            ssh: false,
            route: json!({}),
            target: json!({}),
            command: false,
        }
    }
}

struct Set {
    world: World,
    env: Env,
    kinds: Arc<Kinds>,
    _service: Service,
    /// Every process of a shared connection that the test saw.
    seen: std::sync::Mutex<BTreeSet<i32>>,
}

fn extend(base: &mut Value, more: &Value) {
    let base = base.as_object_mut().expect("an object");
    for (key, value) in more.as_object().expect("an object") {
        base.insert(key.clone(), value.clone());
    }
}

// The fake ssh of the ssh crate, where a -M also fails while the file `fail-host` holds its host, and writes its words
// and the two variables of its questions after those of the -M before it.
fn ssh_script() -> String {
    let script = include_str!("../../ssh/tests/common/fake-ssh.sh");
    let env = "[ -z \"$KSPROXY_FAKE_ENV\" ] || env > \"$KSPROXY_FAKE_ENV\"\n";
    assert!(script.contains(env), "the fake ssh writes its environment");
    let more = concat!(
        "[ -z \"$KSPROXY_FAKE_ENV\" ] || { printf 'ARGV '; printf '%s|' \"$@\"; echo; ",
        "echo \"ASKPASS ${SSH_ASKPASS-}\"; echo \"REQUIRE ${SSH_ASKPASS_REQUIRE-}\"; } >> \"$KSPROXY_FAKE_ENV\"\n",
        "  [ \"$(cat \"${0%/*}/fail-host\" 2>/dev/null)\" != \"$last\" ] || exit 255\n",
    );
    script.replacen(env, more, 1)
}

impl Set {
    async fn new(shape: Shape) -> Set {
        let service = Service::start().await;
        let mut tvs = vec![];
        for name in ["s1", "s2"] {
            let mut tunnel = json!({"host": "bastion1"});
            extend(&mut tunnel, &shape.route);
            tvs.push(json!({"name": name, "tokenEnv": "TVS_TOKEN", "allow": ["read *", "hold"], "tunnel": tunnel}));
        }
        let mut inventory = json!({"tvs": tvs});
        if shape.ssh {
            let mut web = json!({"name": "web1", "host": "web1.example.com", "description": "web box",
                "allow": ["uptime", "fail", "cat *"]});
            extend(&mut web, &shape.target);
            inventory["ssh"] = json!([web]);
        }
        let world = World::new(&inventory);
        if shape.command {
            let held = world.folder.at("command-wait");
            let pid = world.folder.at("command-pid");
            let script = format!(
                "#!/bin/sh\necho $$ > '{pid}.new' && mv '{pid}.new' '{pid}'\nwhile [ -e '{held}' ]; do sleep 0.02; done\necho cmd-value-Tq8\n"
            );
            let script = world.folder.script("command", &script);
            inventory["tvs"][0]["tokenEnv"] = "TVS_CMD_TOKEN".into();
            inventory["secrets"] = json!({"TVS_CMD_TOKEN": {"command": [script]}});
            let file = world.folder.at("c/inventory.json");
            std::fs::write(file, js::stringify(&inventory)).expect("written");
        }
        let mut env = world.folder.env_with_streams(service.port, relay::SCRIPT);
        env.insert("KSPROXY_SSH".into(), world.folder.script("ssh-tunnel", &ssh_script()));
        env.remove("DBUS_SESSION_BUS_ADDRESS");
        for (name, value) in [
            ("NO_COLOR", "1".to_owned()),
            ("TVS_TOKEN", "tok-again-S3CR3T-value".to_owned()),
            ("KSPROXY_HEALTH_MS", "50".to_owned()),
            ("KSPROXY_FAKE_PROCESS", "while :; do sleep 0.1; done".to_owned()),
            ("KSPROXY_FAKE_EXITWAIT", world.folder.at("exit-wait")),
            ("KSPROXY_FAKE_MASTERWAIT", world.folder.at("master-wait")),
        ] {
            env.insert(name.into(), value);
        }
        let log = env["KSPROXY_FAKE_LOG"].clone();
        let mut kinds = ksp_kinds::all();
        kinds.0.push(Arc::new(Tvs { log }));
        Set {
            world,
            env,
            kinds: Arc::new(kinds),
            _service: service,
            seen: Default::default(),
        }
    }

    fn start(&self, adjust: impl FnOnce(&mut Host)) -> Running {
        begin(&self.kinds, &self.env, adjust)
    }

    async fn ready(&self, adjust: impl FnOnce(&mut Host)) -> Running {
        let run = self.start(adjust);
        ready_all(&run, &self.env).await;
        run
    }

    fn file(&self, name: &str) -> String {
        self.world.folder.at(name)
    }

    fn hold(&self, name: &str) {
        std::fs::write(self.file(name), "").expect("written");
    }

    fn let_go(&self, name: &str) {
        std::fs::remove_file(self.file(name)).expect("removed");
    }

    // The log of the fake ssh and of the stand-in kind as short texts.
    fn events(&self) -> Vec<String> {
        let text = std::fs::read_to_string(&self.env["KSPROXY_FAKE_LOG"]).unwrap_or_default();
        // A line that is still being written has no end yet.
        let whole = &text[..text.rfind('\n').map_or(0, |at| at + 1)];
        let short = |line: &str| {
            let words: Vec<&str> = line.split('|').filter(|word| !word.is_empty()).collect();
            let host = words.last().copied().unwrap_or_default();
            if words.first() == Some(&"tvs") {
                words.join(" ")
            } else if words.contains(&"-M") {
                format!("master {host}")
            } else if let Some(at) = words.iter().position(|word| *word == "-O") {
                format!("{} {host}", words[at + 1])
            } else {
                "other".to_owned()
            }
        };
        let lines = whole.lines().filter(|line| line.ends_with('|'));
        lines.map(short).collect()
    }

    fn since(&self, count: usize) -> Vec<String> {
        self.events().split_off(count)
    }

    // The commands of the shared connection to bastion1 from `count` on, and the same without the checks, which the
    // health round also runs.
    fn bastion(&self, count: usize) -> Vec<String> {
        let mut said = self.since(count);
        said.retain(|event| event.ends_with(" bastion1"));
        said
    }

    fn opens(&self, count: usize) -> Vec<String> {
        let mut said = self.bastion(count);
        said.retain(|event| event != "check bastion1");
        said
    }

    fn masters(&self, count: usize) -> usize {
        self.bastion(count).iter().filter(|e| *e == "master bastion1").count()
    }

    fn checks(&self) -> usize {
        self.bastion(0).iter().filter(|e| *e == "check bastion1").count()
    }

    async fn more_checks(&self, more: usize) {
        let want = self.checks() + more;
        until("health rounds", || self.checks() >= want).await;
    }

    fn shared_sockets(&self) -> Vec<String> {
        let dir = paths::socket_dir(&self.env).expect("the folder");
        let entries = std::fs::read_dir(&dir).into_iter().flatten().flatten();
        let names = entries.map(|entry| entry.file_name().to_string_lossy().into_owned());
        names
            .filter(|name| name.starts_with("tnl-"))
            .map(|name| format!("{dir}/{name}"))
            .collect()
    }

    // The pid of the process of the shared connection to bastion1, from its socket file.
    fn master_pid(&self) -> Option<i32> {
        let socket = self.shared_sockets().into_iter().next()?;
        let pid: i32 = js::trim(&std::fs::read_to_string(socket).ok()?).parse().ok()?;
        self.seen.lock().expect("a lock").insert(pid);
        Some(pid)
    }

    // The shared connection dies: its process is killed and its socket is gone.
    fn kill_master(&self) -> i32 {
        let pid = self.master_pid().expect("a shared connection");
        // SAFETY: kill only takes a pid, and this one is of a process that the start of this test made.
        unsafe { libc::kill(pid, libc::SIGKILL) };
        for socket in self.shared_sockets() {
            std::fs::remove_file(socket).ok();
        }
        pid
    }

    fn pids(&self) -> Vec<i32> {
        let text = std::fs::read_to_string(self.file("pids")).unwrap_or_default();
        text.lines().filter_map(|line| line.parse().ok()).collect()
    }

    // What every stop must leave: no process of a shared connection, no stream ssh and no socket file of one.
    async fn nothing_left(&self, pids: &[i32]) {
        until("every ssh process to end", || {
            pids.iter().chain(&self.pids()).all(|pid| !alive(*pid))
        })
        .await;
        assert_eq!(self.shared_sockets(), Vec::<String>::new());
    }

    fn record_names(&self) -> Vec<String> {
        let session = session_of(&self.env);
        let targets = session["targets"].as_array().expect("targets").iter();
        targets.map(|t| js::to_text(&t["name"])).collect()
    }

    fn said(&self, event: &str) -> Vec<String> {
        logged(&self.env, event)
            .iter()
            .map(|e| {
                let message = e.get("message").map(js::to_text).unwrap_or_default();
                js::trim(&format!("{} {message}", js::to_text(&e["target"]))).to_owned()
            })
            .collect()
    }

    // The lines of the terminal and the audit entries about `name` after the stop began.
    fn after_closing(&self, err: &str, name: &str) -> (Vec<String>, Vec<String>) {
        let after = &err[err.find("CLOSING").expect("CLOSING")..];
        let part = format!(" {name} ");
        let lines = after.lines().filter(|line| line.contains(&part)).map(str::to_owned);
        let entries = audit_of(&self.env);
        let closing = entries.iter().position(|e| e["event"] == "session_closing");
        let entries = entries[closing.expect("the stop")..]
            .iter()
            .filter(|e| e["target"] == name)
            .map(|e| js::to_text(&e["event"]));
        (lines.collect(), entries.collect())
    }
}

impl Drop for Set {
    // Whatever a failed test left waiting goes on, and the processes of the shared connections end.
    fn drop(&mut self) {
        for name in ["exit-wait", "master-wait", "command-wait"] {
            std::fs::remove_file(self.file(name)).ok();
        }
        self.master_pid();
        for pid in self.seen.lock().expect("a lock").iter() {
            if command_of(*pid).contains("ControlPath=") {
                // SAFETY: the process of this pid holds the socket folder of this test in its command line.
                unsafe { libc::kill(*pid, libc::SIGKILL) };
            }
        }
    }
}

fn ps(what: &str, pid: i32) -> String {
    let env = Env::from_iter([("PATH".to_owned(), "/usr/bin:/bin".to_owned())]);
    let mut command = ksp_base::exec::command("ps", &env);
    command
        .args(["-o", what, "-p", &pid.to_string()])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped());
    let child = ksp_base::started::spawn_alone(|| command.spawn()).expect("ps");
    let out = child.wait_with_output().expect("ps");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

// A process that ended and waits to be reaped is not alive.
fn alive(pid: i32) -> bool {
    let state = ps("stat=", pid);
    let state = js::trim(&state);
    !state.is_empty() && !state.starts_with('Z')
}

fn command_of(pid: i32) -> String {
    ps("command=", pid)
}

fn up(name: &str) -> (Vec<Said>, Asked) {
    (vec![line(&format!("tvs {name} UP"))], Asked::End(true))
}

fn gone() -> (Vec<Said>, Asked) {
    (Vec::new(), Asked::Closed)
}

fn asked(set: &Set, name: &'static str) -> tokio::task::JoinHandle<(Vec<Said>, Asked)> {
    let env = set.env.clone();
    tokio::spawn(async move { control(&env, name).await })
}

async fn stop(run: Running) -> String {
    let (code, _, err) = run.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    err
}

fn slow_stop(host: &mut Host) {
    host.limits.reconnect_stop = Duration::from_secs(20);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_shared_connection_is_opened_again_only_when_it_is_down() {
    let set = Set::new(Shape::default()).await;
    let run = set.ready(|_| {}).await;
    let first = set.master_pid().expect("a shared connection");
    assert!(alive(first));

    // Up: a reconnect of s1 only checks the connection.
    let count = set.events().len();
    assert_eq!(control(&set.env, "s1").await, up("s1"));
    assert_eq!(set.opens(count), Vec::<String>::new());
    assert!(set.bastion(count).contains(&"check bastion1".to_owned()));
    assert!(
        !set.since(count).iter().any(|e| e.ends_with(" s2")),
        "s2 was not touched"
    );
    assert_eq!(set.master_pid(), Some(first));
    assert!(alive(first));

    // Down: both are said DOWN, and nothing opens the connection again by itself.
    set.kill_master();
    until("the DOWN lines", || set.said("target_down").len() == 2).await;
    for said in set.said("target_down") {
        let gone = |name: &str| {
            said.starts_with(&format!("{name} "))
                && (said.ends_with(&format!(
                    "if it stays down, run ksproxy reconnect {name} or ksproxy start again"
                )) || said == format!("{name} tvs is not answering"))
        };
        assert!(gone("s1") || gone("s2"), "{said}");
    }
    set.more_checks(6).await;
    assert_eq!(set.masters(0), 1, "nothing was opened by itself");

    // A reconnect of s1 opens one new connection, and s2 comes back through its health check.
    let count = set.events().len();
    assert_eq!(control(&set.env, "s1").await, up("s1"));
    assert_eq!(set.opens(count), ["exit bastion1", "exit bastion1", "master bastion1"]);
    let second = set.master_pid().expect("a shared connection");
    assert!(second != first && alive(second));
    until("the UP line of s2", || set.said("target_recovered").len() == 1).await;
    assert_eq!(set.said("target_recovered"), ["s2 tvs is back"]);
    let reconnects = set.said("target_reconnect");
    let names: Vec<&str> = reconnects.iter().filter_map(|said| said.split(' ').next()).collect();
    assert_eq!(names, ["s1", "s1"]);
    let touched = |e: &String| e == "tvs open s2" || e == "tvs close s2" || e == "tvs tunnelTo s2";
    assert!(!set.since(count).iter().any(touched), "s2 was not opened or closed");
    assert_eq!(set.record_names(), ["s1", "s2"]);
    assert_eq!(set.masters(0), 2);

    stop(run).await;
    set.nothing_left(&[first, second]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn two_reconnects_while_the_shared_connection_is_down_open_one_new_connection() {
    let set = Set::new(Shape::default()).await;
    let run = set.ready(|_| {}).await;
    let first = set.kill_master();
    let count = set.events().len();
    let both = tokio::join!(control(&set.env, "s1"), control(&set.env, "s2"));
    assert_eq!(both, (up("s1"), up("s2")));
    assert_eq!(set.masters(count), 1);
    let second = set.master_pid().expect("a shared connection");
    assert!(alive(second));
    stop(run).await;
    set.nothing_left(&[first, second]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_first_server_that_failed_at_start_is_opened_by_a_reconnect_once_it_lets_ksproxy_in() {
    let set = Set::new(Shape {
        ssh: true,
        ..Shape::default()
    })
    .await;
    std::fs::write(set.file("fail-host"), "bastion1").expect("written");
    let run = set.ready(|_| {}).await;
    assert_eq!(
        set.said("target_skipped"),
        ["s1 ssh exited with code 255", "s2 ssh exited with code 255"]
    );
    assert_eq!(set.record_names(), ["web1"]);

    // While the server still refuses: SKIPPED with the text of ssh.
    let count = set.events().len();
    let before = run.err.text().len();
    let refused = (vec![line("tvs s1 SKIPPED ssh exited with code 255")], Asked::End(false));
    assert_eq!(control(&set.env, "s1").await, refused);
    assert_eq!(set.bastion(count), ["exit bastion1", "master bastion1"]);
    until("the SKIPPED line", || run.err.text()[before..].contains("SKIPPED")).await;
    let said = run.err.text()[before..].to_owned();
    let lines: Vec<String> = reconnect_support::rows(&said)
        .into_iter()
        .filter(|line| line.contains(" s1 "))
        .collect();
    assert_eq!(
        lines,
        [
            "tvs s1 REOPEN the owner asked to connect this target again",
            "tvs s1 OPENING",
            "tvs s1 SKIPPED ssh exited with code 255",
        ]
    );
    let opening = set.said("target_opening");
    assert_eq!(
        opening.iter().rfind(|said| said.starts_with("s1 ")).map(String::as_str),
        Some("s1 token from TVS_TOKEN, through bastion1")
    );
    assert_eq!(set.record_names(), ["web1"]);

    set.let_go("fail-host");
    let count = set.events().len();
    assert_eq!(control(&set.env, "s1").await, up("s1"));
    assert_eq!(set.opens(count), ["exit bastion1", "master bastion1"]);
    let pid = set.master_pid().expect("a shared connection");
    assert_eq!(set.record_names(), ["web1", "s1"]);
    // s2 is not opened by the reconnect of s1, nor by the health check.
    set.more_checks(4).await;
    let s2 = |e: &String| e == "tvs open s2" || e == "tvs tunnelTo s2";
    assert!(!set.events().iter().any(s2));
    assert_eq!(set.record_names(), ["web1", "s1"]);
    // Its own reconnect opens it over the connection that answers.
    let count = set.events().len();
    assert_eq!(control(&set.env, "s2").await, up("s2"));
    assert_eq!(set.opens(count), Vec::<String>::new());
    assert_eq!(set.record_names(), ["web1", "s1", "s2"]);
    stop(run).await;
    set.nothing_left(&[pid]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reconnect_during_a_stop_opens_no_shared_connection_also_when_it_outlives_the_wait() {
    let set = Set::new(Shape::default()).await;
    let run = set
        .ready(|host| host.limits.reconnect_stop = Duration::from_millis(300))
        .await;
    let first = set.kill_master();
    // The exit request that closes the old connection for the reconnect waits.
    set.hold("exit-wait");
    let count = set.events().len();
    let pending = asked(&set, "s1");
    until("the exit request", || {
        set.bastion(count).contains(&"exit bastion1".to_owned())
    })
    .await;
    run.signals.send(Signal::Interrupt);
    // The stop waited for the reconnect, closed s2, and closes the shared connections now.
    until("the close of s2", || {
        set.since(count).contains(&"tvs close s2".to_owned())
    })
    .await;
    set.let_go("exit-wait");
    let (code, _, err) = run.ended().await;
    assert_eq!(code, Ok(0), "{err}");
    assert_eq!(pending.await.expect("the answer"), gone());
    assert_eq!(set.masters(count), 0, "no connection was opened after the stop");
    set.nothing_left(&[first]).await;
}

// A stop during an ssh -M that a reconnect started ends that ssh at once: the start returns well inside the wait for
// reconnects, which is set large so that it never ends the test.
async fn stop_during_master(set: &Set, run: Running, name: &'static str, host: &str) -> String {
    set.hold("master-wait");
    let count = set.events().len();
    let before = set.pids().len();
    let pending = asked(set, name);
    let master = format!("master {host}");
    until("the -M of the reconnect", || set.since(count).contains(&master)).await;
    let held = || {
        let new = set.pids().split_off(before);
        new.into_iter().find(|pid| command_of(*pid).contains(" -M "))
    };
    until("the pid of the -M", || held().is_some()).await;
    let held = held().expect("a pid");
    let from = Instant::now();
    let err = stop(run).await;
    let took = from.elapsed();
    assert!(took < Duration::from_secs(8), "the stop took {took:?}");
    assert!(!alive(held), "the -M is gone when start returns");
    let dir = paths::socket_dir(&set.env).expect("the folder");
    let left = std::fs::read_dir(dir).into_iter().flatten().count();
    assert_eq!(left, 0, "no socket file and no pid file");
    assert_eq!(pending.await.expect("the answer"), gone());
    let masters: Vec<String> = set
        .since(count)
        .into_iter()
        .filter(|e| e.starts_with("master "))
        .collect();
    assert_eq!(masters, [master]);
    err
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_during_the_reconnect_of_an_ssh_target_ends_its_ssh_at_once() {
    let set = Set::new(Shape {
        ssh: true,
        ..Shape::default()
    })
    .await;
    let run = set.ready(slow_stop).await;
    let err = stop_during_master(&set, run, "web1", "web1.example.com").await;
    // The open that the stop ended failed: it counts as a late open.
    assert_eq!(set.after_closing(&err, "web1"), (Vec::new(), Vec::new()));
    assert!(err.lines().last().is_some_and(|line| line.contains("CLOSED")), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_during_the_m_of_a_shared_connection_of_a_reconnect_ends_that_ssh_at_once() {
    let set = Set::new(Shape::default()).await;
    let run = set.ready(slow_stop).await;
    let first = set.kill_master();
    let err = stop_during_master(&set, run, "s1", "bastion1").await;
    assert_eq!(set.after_closing(&err, "s1"), (Vec::new(), Vec::new()));
    set.nothing_left(&[first]).await;
}

// s1 takes its value from a credential command that is held, while the shared connection is killed and a reconnect of
// s2 starts a new -M that is held too. Once the command of s1 ends, its open asks for the shared connection and gets
// the -M of s2.
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_while_a_reconnect_waits_for_the_m_of_another_leaves_no_line_of_it() {
    let set = Set::new(Shape {
        command: true,
        ..Shape::default()
    })
    .await;
    let run = set.ready(slow_stop).await;
    std::fs::remove_file(set.file("command-pid")).expect("the command ran at start");
    set.hold("command-wait");
    let first = asked(&set, "s1");
    let pid_file = set.file("command-pid");
    until("the command of s1", || std::fs::metadata(&pid_file).is_ok()).await;
    let command: i32 = js::trim(&std::fs::read_to_string(&pid_file).expect("the pid"))
        .parse()
        .expect("a pid");
    let old = set.kill_master();
    set.hold("master-wait");
    let count = set.events().len();
    let second = asked(&set, "s2");
    until("the -M of s2", || set.masters(count) == 1).await;
    set.let_go("command-wait");
    until("the command of s1 to end", || !alive(command)).await;
    // The open of s1 goes on from the value to the shared connection within this time; the case holds also when it
    // did not get there.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let err = stop(run).await;
    for pending in [first, second] {
        assert_eq!(pending.await.expect("the answer"), gone());
    }
    for name in ["s1", "s2"] {
        assert_eq!(set.after_closing(&err, name), (Vec::new(), Vec::new()), "{name}");
    }
    assert_eq!(set.masters(count), 1);
    let mut pids = set.pids();
    pids.push(old);
    set.nothing_left(&pids).await;
}

// The begin of start: a stop while an ssh -M connects waits for it.
async fn stop_during_the_begin(ssh: bool, host: &str) {
    let set = Set::new(Shape {
        ssh,
        ..Shape::default()
    })
    .await;
    set.hold("master-wait");
    let run = set.start(|_| {});
    let master = format!("master {host}");
    until("the -M at the begin", || set.events().contains(&master)).await;
    let held = || set.pids().into_iter().find(|pid| command_of(*pid).contains(" -M "));
    until("the pid of the -M", || held().is_some()).await;
    let held = held().expect("a pid");
    run.signals.send(Signal::Interrupt);
    let ended = tokio::spawn(run.ended());
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!ended.is_finished(), "the stop waits for the ssh");
    assert!(alive(held), "the ssh was not ended");
    set.let_go("master-wait");
    ended.await.expect("the start").0.expect("an exit code");
    let masters: Vec<String> = set.events().into_iter().filter(|e| e.starts_with("master ")).collect();
    assert_eq!(masters, [master]);
    until("the -M to end", || !alive(held)).await;
    let dir = paths::socket_dir(&set.env).expect("the folder");
    until("an empty socket folder", || {
        std::fs::read_dir(&dir).into_iter().flatten().count() == 0
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn at_the_begin_a_stop_during_the_m_of_an_ssh_target_waits_for_that_ssh() {
    stop_during_the_begin(true, "web1.example.com").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn at_the_begin_a_stop_during_the_m_of_a_shared_connection_waits_for_that_ssh() {
    stop_during_the_begin(false, "bastion1").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_during_the_route_step_of_a_reconnect_does_not_open_the_target() {
    let set = Set::new(Shape::default()).await;
    let run = set.ready(slow_stop).await;
    let first = set.kill_master();
    set.hold("master-wait");
    let count = set.events().len();
    let pending = asked(&set, "s1");
    until("the -M of the reconnect", || set.masters(count) == 1).await;
    run.signals.send(Signal::Interrupt);
    until("the stop to begin", || !logged(&set.env, "session_closing").is_empty()).await;
    set.let_go("master-wait");
    let (code, _, err) = run.ended().await;
    assert_eq!(code, Ok(0), "{err}");
    assert_eq!(pending.await.expect("the answer"), gone());
    assert_eq!(set.after_closing(&err, "s1"), (Vec::new(), Vec::new()));
    assert!(!set.since(count).contains(&"tvs open s1".to_owned()));
    assert!(!set.since(count).contains(&"tvs tunnelTo s1".to_owned()));
    let mut pids = set.pids();
    pids.push(first);
    set.nothing_left(&pids).await;
}

/// The words of a -M, and SSH_ASKPASS and SSH_ASKPASS_REQUIRE as it saw them.
type Seen = (Vec<String>, String, String);

fn masters_seen(file: &str, host: &str) -> Vec<Seen> {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let mut seen: Vec<Seen> = Vec::new();
    for line in text.lines() {
        if let Some(words) = line.strip_prefix("ARGV ") {
            let words = words.split('|').filter(|w| !w.is_empty()).map(str::to_owned);
            seen.push((words.collect(), String::new(), String::new()));
        } else if let (Some(value), Some(last)) = (line.strip_prefix("ASKPASS "), seen.last_mut()) {
            last.1 = value.to_owned();
        } else if let (Some(value), Some(last)) = (line.strip_prefix("REQUIRE "), seen.last_mut()) {
            last.2 = value.to_owned();
        }
    }
    seen.retain(|(words, ..)| words.last().is_some_and(|word| word == host));
    seen
}

// The -M of a reconnect cannot ask a question, and the -M at the begin of start is as before.
async fn batch_mode(ssh: bool, extra: bool) {
    let options = ["Port=2222", "ProxyJump=hop1.example.com"];
    let more = if extra {
        json!({"options": options, "jumps": ["ssh inner1.example.com"]})
    } else {
        json!({})
    };
    let (route, target) = if ssh { (json!({}), more) } else { (more, json!({})) };
    let set = Set::new(Shape {
        ssh,
        route,
        target,
        ..Shape::default()
    })
    .await;
    let log = set.file("ssh-env.log");
    let mut env = set.env.clone();
    env.insert("KSPROXY_FAKE_ENV".into(), log.clone());
    env.remove("SSH_ASKPASS");
    env.remove("SSH_ASKPASS_REQUIRE");
    let run = begin(&set.kinds, &env, |_| {});
    ready_all(&run, &env).await;
    let (host, name) = if ssh {
        ("web1.example.com", "web1")
    } else {
        ("bastion1", "s1")
    };
    let first = masters_seen(&log, host);
    assert_eq!(first.len(), 1, "{first:?}");
    let (words, askpass, require) = first[0].clone();
    assert!(!words.iter().any(|w| w == "BatchMode=yes"), "{words:?}");
    assert_eq!((askpass.as_str(), require.as_str()), ("", ""));
    if extra {
        for option in options {
            assert!(words.iter().any(|w| w == option), "{words:?}");
        }
    }
    if !ssh {
        set.kill_master();
    }
    assert_eq!(control(&env, name).await.1, Asked::End(true));
    let again = masters_seen(&log, host).split_off(1);
    assert_eq!(again.len(), 1, "{again:?}");
    // -o BatchMode=yes first, before every -o of the options, and every other word as at the begin.
    let mut expected = words.clone();
    expected.splice(3..3, ["-o".to_owned(), "BatchMode=yes".to_owned()]);
    assert_eq!(again[0].0, expected);
    let at = |word: &str| again[0].0.iter().position(|w| w == word).expect("a word");
    assert_eq!(at("-o") + 1, at("BatchMode=yes"));
    assert_eq!((again[0].1.as_str(), again[0].2.as_str()), ("/usr/bin/false", "force"));
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_m_of_a_reconnect_of_a_shared_connection_cannot_ask_a_question() {
    batch_mode(false, false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_m_of_a_reconnect_of_a_shared_connection_with_options_and_jumps_cannot_ask_a_question() {
    batch_mode(false, true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_m_of_a_reconnect_of_an_ssh_target_cannot_ask_a_question() {
    batch_mode(true, false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_m_of_a_reconnect_of_an_ssh_target_with_options_and_jumps_cannot_ask_a_question() {
    batch_mode(true, true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn options_cannot_switch_batch_mode_off() {
    let off = json!({"options": ["BatchMode=no"]});
    for (route, target) in [(off.clone(), json!({})), (json!({}), off)] {
        let set = Set::new(Shape {
            ssh: true,
            route,
            target,
            ..Shape::default()
        })
        .await;
        let (code, _, err) = set.start(|_| {}).ended().await;
        assert_eq!(code, Ok(1), "{err}");
        assert!(err.contains("BatchMode"), "{err}");
        assert_eq!(set.events(), Vec::<String>::new(), "no ssh ran");
    }
}
