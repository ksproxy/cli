//! test/command-ping.test.js, the cases that launch `ksproxy start`: a `command` target with a ping, with a stand-in
//! CLI that is a shell script. It notes each run of its own and does what the file `mode` beside it says.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

#[path = "support/fake.rs"]
mod fake;
#[path = "support/session.rs"]
mod session;
mod support;

use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

use ksp_start::start::StartOptions;
use ksp_wire::control::{Asked, ask_control};
use serde_json::{Value, json};
use session::{Running, World, run};

const SECRET: &str = "ping-S3CR3T-4c81aa-unmistakable";
const SECRET_VAR: &str = "CMD_PING_TEST_SECRET";

/// The CLI and the world whose target `shop` runs it.
struct Shop {
    world: World,
    dir: String,
}

fn shop(entry: Value) -> Shop {
    let folder = std::env::temp_dir().join(format!("ksp-ping-{}-{}", tmp_names::tag(), unique()));
    std::fs::create_dir_all(&folder).expect("a folder");
    let dir = folder.canonicalize().expect("its path").display().to_string();
    let program = format!("{dir}/shopctl");
    let script = "#!/bin/sh\ndir=$(dirname \"$0\")\nenv > \"$dir/env\"\npwd > \"$dir/cwd\"\necho \"$$ $*\" >> \"$dir/runs\"\n\
        [ -f \"$dir/mode\" ] && . \"$dir/mode\"\nexit 0\n";
    std::fs::write(&program, script).expect("the CLI");
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).expect("a program");
    let mut target = json!({
        "name": "shop", "program": program, "args": ["--region", "eu"],
        "env": { "SHOP_TOKEN": { "from": "env", "key": SECRET_VAR }, "SHOP_MODE": "plain" },
        "allow": ["usage *"], "ping": "status --quick", "pingEvery": 5,
    });
    for (key, value) in entry.as_object().expect("fields") {
        match value {
            Value::Null => target.as_object_mut().expect("a target").shift_remove(key),
            value => target
                .as_object_mut()
                .expect("a target")
                .insert(key.clone(), value.clone()),
        };
    }
    let mut world = World::new(&json!({ "targets": { "command": [target] } }));
    world.env.insert(SECRET_VAR.into(), SECRET.into());
    Shop { world, dir }
}

fn unique() -> usize {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
}

impl Drop for Shop {
    fn drop(&mut self) {
        for pid in self.pids() {
            // SAFETY: a program that this test started.
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

impl Shop {
    /// What the next run does, as words of the shell.
    fn mode(&self, script: &str) {
        std::fs::write(format!("{}/mode.part", self.dir), format!("{script}\n")).expect("written");
        std::fs::rename(format!("{}/mode.part", self.dir), format!("{}/mode", self.dir)).expect("renamed");
    }

    fn runs(&self) -> Vec<String> {
        let text = std::fs::read_to_string(format!("{}/runs", self.dir)).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }

    /// When the runs were that left a file `at.PID`, the first first.
    fn times(&self) -> Vec<std::time::SystemTime> {
        let files = std::fs::read_dir(&self.dir).expect("the folder");
        let mut times: Vec<_> = files
            .filter_map(Result::ok)
            .filter(|file| file.file_name().to_string_lossy().starts_with("at."))
            .filter_map(|file| file.metadata().ok()?.modified().ok())
            .collect();
        times.sort();
        times
    }

    fn clear(&self) {
        std::fs::remove_file(format!("{}/runs", self.dir)).ok();
    }

    fn pids(&self) -> Vec<i32> {
        let runs = self.runs();
        let pid = |line: &String| line.split(' ').next()?.parse().ok();
        runs.iter().filter_map(pid).collect()
    }

    /// A start with a second of `pingEvery` that lasts this long, and with the texts of its lines.
    fn launch(&self, second_ms: u64) -> Running {
        let options = StartOptions {
            all: true,
            verbose: true,
            ..StartOptions::default()
        };
        run(&self.world.env, options, |host| {
            host.limits.ping_second = Duration::from_millis(second_ms);
        })
    }

    async fn reconnect(&self) -> (bool, Vec<String>) {
        let socket = ksp_base::paths::control_socket_path(&self.world.env).expect("a path");
        // The socket is made just after the last lines of the start.
        until("the control socket", || std::path::Path::new(&socket).exists()).await;
        let mut lines = Vec::new();
        let ended = ask_control(&socket, "shop", |message| {
            lines.push(format!("{message:?}"));
            true
        })
        .await;
        let Asked::End(ok) = ended else {
            panic!("no end: {lines:?}");
        };
        (ok, lines)
    }
}

async fn until(what: &str, done: impl Fn() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(20), "waited for {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn wait(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only asks whether the process is there.
    unsafe { libc::kill(pid, 0) == 0 }
}

/// The lines of the target that hold this word.
fn lines(text: &str, word: &str) -> Vec<String> {
    let found = |line: &&str| line.contains("shop") && ksp_base::js::split_space(line).contains(&word);
    text.lines().filter(found).map(str::to_owned).collect()
}

fn line_ends(running: &Running, word: &str, end: &str) -> bool {
    lines(&running.err.text(), word).iter().any(|line| line.ends_with(end))
}

#[tokio::test(flavor = "multi_thread")]
async fn open_runs_the_ping_once_in_a_private_folder_and_no_call_is_audited() {
    let shop = shop(json!({}));
    let running = shop.launch(60_000);
    running.ready().await;
    let runs = shop.runs();
    assert_eq!(runs.len(), 1);
    assert!(runs[0].ends_with(" --region eu status --quick"), "{runs:?}");
    let env = std::fs::read_to_string(format!("{}/env", shop.dir)).expect("an environment");
    assert!(env.contains(&format!("SHOP_TOKEN={SECRET}\n")), "{env}");
    assert!(env.contains("SHOP_MODE=plain\n"), "{env}");
    assert!(!env.contains(SECRET_VAR), "{env}");
    let cwd = std::fs::read_to_string(format!("{}/cwd", shop.dir)).expect("a folder");
    assert!(cwd.contains("/s/run/"), "{cwd}");
    assert_eq!(lines(&running.err.text(), "UP").len(), 1, "{}", running.err.text());
    assert_eq!(running.stop().await.0, Ok(0));
    assert!(shop.world.log().iter().all(|entry| entry["event"] != "call"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ping_that_fails_at_open_skips_the_target_with_its_line_and_the_secret_hidden() {
    let shop = shop(json!({}));
    shop.mode("echo \"refused token $SHOP_TOKEN here\" >&2; exit 2");
    let (_, out, err) = shop.launch(20).ended().await;
    let found = lines(&err, "SKIPPED");
    assert!(
        found.iter().any(|line| line.ends_with("refused token [hidden] here")),
        "{out}{err}"
    );
    assert!(!format!("{out}{err}").contains(SECRET));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ping_whose_program_cannot_start_skips_the_target() {
    let shop = shop(json!({}));
    std::fs::write(format!("{}/shopctl", shop.dir), "#!/no/such/interpreter\n").expect("written");
    let (_, _, err) = shop.launch(20).ended().await;
    let found = lines(&err, "SKIPPED");
    assert!(
        found.iter().any(|line| line.contains("could not start the program: ")),
        "{err}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ping_on_the_timer_says_down_once_then_up_once() {
    let shop = shop(json!({}));
    let running = shop.launch(20);
    running.ready().await;
    // It prints "up" and fails: still DOWN.
    shop.mode("echo up; exit 1");
    until("the DOWN line", || line_ends(&running, "DOWN", "up")).await;
    let seen = shop.runs().len();
    until("two more pings", || shop.runs().len() >= seen + 2).await;
    shop.mode("");
    until("the UP line", || line_ends(&running, "UP", "the ping passed")).await;
    let seen = shop.runs().len();
    until("two more pings", || shop.runs().len() >= seen + 2).await;
    let text = running.err.text();
    assert_eq!(lines(&text, "DOWN").len(), 1, "{text}");
    assert!(!text.contains("the call service is back"), "{text}");
    assert_eq!(running.stop().await.0, Ok(0));
    assert!(shop.world.log().iter().all(|entry| entry["event"] != "call"));
}

#[tokio::test(flavor = "multi_thread")]
async fn one_ping_runs_at_a_time_and_a_stop_ends_it() {
    let shop = shop(json!({}));
    let running = shop.launch(20);
    running.ready().await;
    shop.mode("exec sleep 60");
    shop.clear();
    until("a ping that hangs", || shop.runs().len() == 1).await;
    wait(500).await;
    assert_eq!(shop.runs().len(), 1);
    let pid = shop.pids()[0];
    assert_eq!(running.stop().await.0, Ok(0));
    until("the ping to be gone", || !alive(pid)).await;
    wait(300).await;
    assert_eq!(shop.runs().len(), 1, "no timer is left");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reconnect_runs_the_ping_again_and_the_timer_goes_on() {
    let shop = shop(json!({}));
    let running = shop.launch(20);
    running.ready().await;
    shop.mode("echo gone >&2; exit 1");
    let (ok, said) = shop.reconnect().await;
    assert!(
        !ok && said.last().is_some_and(|line| line.contains("cmd shop SKIPPED gone")),
        "{said:?}"
    );
    shop.mode("");
    shop.clear();
    let (ok, said) = shop.reconnect().await;
    assert!(ok && said.len() == 1 && said[0].contains("cmd shop UP"), "{said:?}");
    until("a ping of the timer", || shop.runs().len() >= 2).await;
    shop.mode("echo away >&2; exit 1");
    until("the DOWN line", || line_ends(&running, "DOWN", "away")).await;
    assert_eq!(running.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_without_ping_runs_nothing() {
    let shop = shop(json!({ "ping": null, "pingEvery": null }));
    let running = shop.launch(20);
    running.ready().await;
    wait(500).await;
    assert_eq!(running.stop().await.0, Ok(0));
    assert!(shop.runs().is_empty(), "{:?}", shop.runs());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_ping_is_asked_at_ping_every_not_at_the_health_round() {
    let mut shop = shop(json!({}));
    shop.world.env.insert("KSPROXY_HEALTH_MS".into(), "200".into());
    // Each run leaves a file of its own, whose time is that of the run.
    shop.mode(": > \"$dir/at.$$\"");
    // Every 5 seconds of 400 ms: due after 2 s.
    let running = shop.launch(400);
    running.ready().await;
    until("the ping of the timer", || shop.times().len() >= 2).await;
    let times = shop.times();
    let between = times[1].duration_since(times[0]).expect("the second run is later");
    // At the round it would have come after 200 ms. A slow machine makes it later, never earlier.
    assert!(between >= Duration::from_millis(1800), "{between:?}");
    assert_eq!(running.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_while_the_ping_of_open_runs_ends_it_with_no_skipped_line() {
    let shop = shop(json!({}));
    shop.mode("exec sleep 60");
    let running = shop.launch(20);
    until("the ping of open", || shop.runs().len() == 1).await;
    let pid = shop.pids()[0];
    let (_, out, err) = running.stop().await;
    assert!(!format!("{out}{err}").contains("SKIPPED"), "{out}{err}");
    until("the ping to be gone", || !alive(pid)).await;
}

/// A start whose timer has a ping that hangs, and then a reconnect.
async fn reconnected_over_a_hung_ping(shop: &Shop) -> (Running, i32) {
    let running = shop.launch(20);
    running.ready().await;
    shop.mode("exec sleep 60");
    shop.clear();
    until("a ping that hangs", || shop.runs().len() == 1).await;
    let pid = shop.pids()[0];
    shop.mode("");
    let started = Instant::now();
    assert!(shop.reconnect().await.0);
    assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
    (running, pid)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reconnect_ends_the_ping_of_the_old_entry_and_a_stop_after_it_is_quick() {
    let shop = shop(json!({}));
    let (running, pid) = reconnected_over_a_hung_ping(&shop).await;
    until("the old ping to be gone", || !alive(pid)).await;
    let started = Instant::now();
    assert_eq!(running.stop().await.0, Ok(0));
    assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
async fn after_three_reconnects_one_timer_pings_the_target() {
    let shop = shop(json!({}));
    let running = shop.launch(100);
    running.ready().await;
    for _ in 0..3 {
        assert!(shop.reconnect().await.0);
    }
    let began = Instant::now();
    shop.clear();
    // One timer of 500 ms gives a ping in each 500 ms that went by, and one more; four timers would give four times as
    // many. A busy machine takes longer than asked, so the time that went by is measured.
    wait(2400).await;
    until("a ping", || !shop.runs().is_empty()).await;
    let count = shop.runs().len();
    let most = began.elapsed().as_millis() / 500 + 2;
    assert!(
        u128::try_from(count).expect("a count") <= most,
        "{count} pings, at most {most}"
    );
    assert_eq!(running.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ping_that_cannot_run_at_all_says_down_on_the_timer() {
    let shop = shop(json!({}));
    let running = shop.launch(20);
    running.ready().await;
    let folder = shop.world.state("run");
    // A ping can make the folder again between the two steps, so both are tried until the file stands.
    until("a file in place of the folder", || {
        std::fs::remove_dir_all(&folder).ok();
        std::fs::write(&folder, "").is_ok()
    })
    .await;
    until("the DOWN line", || {
        line_ends(&running, "DOWN", "the ping could not run")
    })
    .await;
    assert_eq!(running.stop().await.0, Ok(0));
}
