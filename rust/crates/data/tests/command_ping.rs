//! The ping of a command target (test/command-ping.test.js): what the kind itself does at open, at doctor and for the
//! health check. The cases that run `ksproxy start` as a whole are of the part that starts.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use ksp_base::traits::{CheckCtx, Checkup, Kind, OpenCtx, OpenFailed, Opened, ProbeEvery, ValidateCtx};
use ksp_base::{Env, Object, stand_ins};
use ksp_data::command::CommandKind;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::watch;

const SECRET: &str = "ping-S3CR3T-4c81aa-unmistakable";

/// A folder of this test alone, removed at its end.
struct Temp(PathBuf);

impl Temp {
    fn new() -> Temp {
        static MADE: AtomicUsize = AtomicUsize::new(0);
        let n = MADE.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("ksp-ping-{}-{n}", tmp_names::tag()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir.canonicalize().unwrap())
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_owned()
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// A stand-in for the CLI: `/bin/sh` runs a script that writes down what it got and then does what `mode` says. (No
/// freshly written file is executed, which another thread of the tests could hold open.)
struct Cli {
    dir: Temp,
    state: Temp,
}

impl Cli {
    fn new() -> Cli {
        let cli = Cli {
            dir: Temp::new(),
            state: Temp::new(),
        };
        let script = concat!(
            "d=$(dirname \"$0\")\n",
            "printf '%s\\n' \"$@\" > \"$d/argv\"\n",
            "env > \"$d/env\"\n",
            "pwd -P > \"$d/cwd\"\n",
            "echo $$ >> \"$d/runs\"\n",
            ". \"$d/mode\"\n",
        );
        std::fs::write(cli.dir.path("cli.sh"), script).unwrap();
        cli.mode("");
        cli
    }

    fn mode(&self, script: &str) {
        std::fs::write(self.dir.path("mode"), script).unwrap();
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.path(name)).unwrap_or_default()
    }

    fn runs(&self) -> Vec<i32> {
        self.read("runs").lines().filter_map(|l| l.parse().ok()).collect()
    }

    fn env(&self) -> Env {
        let mut env = Env::new();
        env.insert("PATH".into(), "/usr/bin:/bin".into());
        env.insert("KSPROXY_STATE_DIR".into(), self.state.path("state"));
        env.insert("KSPROXY_CONFIG_DIR".into(), self.state.path("config"));
        env.insert("HOME".into(), self.state.path("home"));
        env
    }

    /// The validated target whose program is the stand-in, with the fields of `more`.
    fn target(&self, more: Value) -> Object {
        let mut entry = json!({
            "name": "shop",
            "program": "/bin/sh",
            "args": [self.dir.path("cli.sh"), "--region", "eu"],
            "env": { "SHOP_TOKEN": { "fromEnv": "SHOP_SECRET" }, "SHOP_MODE": "plain" },
            "allow": ["usage *"],
            "ping": "status --quick",
        });
        for (key, value) in more.as_object().unwrap() {
            if value.is_null() {
                entry.as_object_mut().unwrap().shift_remove(key);
            } else {
                entry[key] = value.clone();
            }
        }
        validate(&entry).unwrap()
    }
}

fn validate(entry: &Value) -> Result<Object, String> {
    let reviewers = Object::new();
    let mut seen_ports = BTreeSet::new();
    let mut ctx = ValidateCtx {
        reviewers: &reviewers,
        seen_ports: &mut seen_ports,
    };
    let place = "command \"r\"";
    CommandKind
        .validate(entry.as_object().unwrap(), place, &mut ctx)
        .map_err(|e| e.0)
}

fn secrets() -> Env {
    [("SHOP_SECRET".to_owned(), SECRET.to_owned())].into()
}

fn secrets_of(value: &str) -> Env {
    [("SHOP_SECRET".to_owned(), value.to_owned())].into()
}

fn opened(target: &Object) -> Opened {
    let mut extras = Object::new();
    extras.insert("program".into(), target["program"].clone());
    Opened {
        target: target.clone(),
        extras,
        ..Opened::default()
    }
}

async fn open_with(
    target: &Object,
    env: &Env,
    secrets: &Env,
    stop: watch::Receiver<bool>,
    checking: bool,
) -> Result<Opened, OpenFailed> {
    let ctx = OpenCtx {
        env,
        session_dir: "",
        secret_files: &[],
        secret_files_problem: None,
        prepared: None,
        secrets,
        stop,
        say: Arc::new(|_, _| {}),
        ssh: Arc::new(stand_ins::StandInSsh::default()),
        files: Arc::new(stand_ins::StandInFiles::default()),
        tunnel: None,
        login: None,
        on_refused: None,
        askpass: None,
        missing_secrets: None,
        reconnect: false,
        extra_ca_bundle: None,
        verbose: false,
        in_screen: false,
        checking,
    };
    CommandKind.open(target, ctx).await
}

async fn open(cli: &Cli, target: &Object) -> Result<Opened, String> {
    let (_stop, stop) = watch::channel(false);
    open_with(target, &cli.env(), &secrets(), stop, false)
        .await
        .map_err(|failed| failed.error)
}

async fn doctor_with(
    target: &Object,
    env: &Env,
    secrets: &Env,
    limit: Duration,
    stop: watch::Receiver<bool>,
) -> Checkup {
    let opened = opened(target);
    let ctx = CheckCtx {
        env,
        secrets,
        time_limit: limit,
        stop,
        opened: &opened,
        extra_ca_bundle: None,
    };
    CommandKind.doctor(ctx).await
}

async fn doctor_of(cli: &Cli, target: &Object, secrets: &Env, ms: u64) -> (bool, String) {
    let (_stop, stop) = watch::channel(false);
    let limit = Duration::from_millis(ms);
    let checkup = doctor_with(target, &cli.env(), secrets, limit, stop).await;
    (checkup.ok, checkup.detail)
}

async fn doctor(cli: &Cli, target: &Object, ms: u64) -> (bool, String) {
    doctor_of(cli, target, &secrets(), ms).await
}

async fn probe(cli: &Cli, target: &Object) -> Option<String> {
    let (_stop, stop) = watch::channel(false);
    let (env, secrets, opened) = (cli.env(), secrets(), opened(target));
    let ctx = CheckCtx {
        env: &env,
        secrets: &secrets,
        time_limit: Duration::from_secs(30),
        stop,
        opened: &opened,
        extra_ca_bundle: None,
    };
    CommandKind.probe(&Object::new(), ctx).await
}

fn alive(pid: i32) -> bool {
    // SAFETY: the signal 0 sends nothing; it only asks whether the process is there.
    unsafe { libc::kill(pid, 0) == 0 }
}

async fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let began = Instant::now();
    while !done() {
        assert!(began.elapsed() < Duration::from_secs(20), "no {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[test]
fn ping_and_ping_every_are_validated() {
    let one = |more: Value| {
        let mut entry = json!({ "name": "r", "program": "/bin/x" });
        entry.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        validate(&entry)
    };
    let target = one(json!({ "ping": "status  --quick", "pingEvery": 60 })).unwrap();
    assert_eq!(target["ping"], "status  --quick");
    assert_eq!(target["pingEvery"], 60);
    for (every, held) in [(None, 30), (Some(5), 5), (Some(3600), 3600)] {
        let mut more = json!({ "ping": "status" });
        if let Some(every) = every {
            more["pingEvery"] = every.into();
        }
        assert_eq!(one(more).unwrap()["pingEvery"], held);
    }
    let without = one(json!({})).unwrap();
    assert!(!without.contains_key("ping") && !without.contains_key("pingEvery"));
    // A tab is no control character here.
    assert_eq!(one(json!({ "ping": "a\tb" })).unwrap()["ping"], "a\tb");
    assert!(one(json!({ "ping": "x".repeat(4096) })).is_ok());
    let bad = "command \"r\": ping: must be the words of a command: a text of at most 4096 bytes, not empty, without control characters";
    for value in [
        json!(5),
        json!(null),
        json!(["status"]),
        json!(""),
        json!("   "),
        json!("\u{a0}"),
        json!("a\nb"),
        json!("a\u{7}"),
        json!("a\u{7f}"),
        json!("x".repeat(4097)),
    ] {
        assert_eq!(one(json!({ "ping": value })).unwrap_err(), bad, "{value}");
    }
    let bad = "command \"r\": pingEvery: must be an integer from 5 to 3600";
    for value in [json!(4), json!(3601), json!(5.5), json!("30"), json!(null)] {
        let got = one(json!({ "ping": "status", "pingEvery": value }));
        assert_eq!(got.unwrap_err(), bad, "{value}");
    }
    let got = one(json!({ "pingEvery": 30 }));
    assert_eq!(got.unwrap_err(), "command \"r\": pingEvery: needs \"ping\"");
    // The keys of a target in the order of Node.
    let target = one(json!({ "ping": "status" })).unwrap();
    let keys: Vec<&str> = target.keys().map(String::as_str).collect();
    assert_eq!(&keys[keys.len() - 3..], ["block", "ping", "pingEvery"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn open_runs_the_ping_once_with_the_arguments_and_the_secrets_in_a_private_folder() {
    let cli = Cli::new();
    let target = cli.target(json!({}));
    let opened = open(&cli, &target).await.unwrap();
    assert_eq!(opened.extras["program"], "/bin/sh");
    assert_eq!(cli.runs().len(), 1);
    assert_eq!(cli.read("argv"), "--region\neu\nstatus\n--quick\n");
    let env = format!("\n{}", cli.read("env"));
    assert!(env.contains(&format!("\nSHOP_TOKEN={SECRET}\n")), "{}", env.len());
    assert!(env.contains("\nSHOP_MODE=plain\n"));
    assert!(!env.contains("SHOP_SECRET="));
    let cwd = cli.read("cwd");
    let root = std::path::Path::new(ksp_base::js::trim_end(&cwd))
        .parent()
        .unwrap()
        .to_owned();
    assert_eq!(root, std::path::Path::new(&cli.state.path("state/run")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_ping_gives_its_first_line_with_secrets_hidden() {
    let cases = [
        (
            "printf '\\nnot logged in\\nsecond\\n' >&2; echo other; exit 2",
            "not logged in",
        ),
        ("printf 'no session\\nmore\\n'; exit 2", "no session"),
        ("printf '\\033[31mred\\007 line\\n' >&2; exit 2", "red  line"),
        (
            "echo \"refused token $SHOP_TOKEN here\" >&2; exit 2",
            "refused token [hidden] here",
        ),
        ("exit 3", "the ping exited with code 3"),
        ("echo up; exit 1", "up"),
        ("kill -9 $$", "the ping ended without an exit code"),
    ];
    for (mode, line) in cases {
        let cli = Cli::new();
        cli.mode(mode);
        let failed = open(&cli, &cli.target(json!({}))).await.err().unwrap();
        assert_eq!(failed, line, "{mode}");
        let (_stop, stop) = watch::channel(false);
        let target = cli.target(json!({}));
        let failed = open_with(&target, &cli.env(), &secrets(), stop, false).await;
        assert!(!failed.err().unwrap().late, "{mode}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_line_is_cut_at_300() {
    let cli = Cli::new();
    cli.mode(&format!("echo {} >&2; exit 2", "z".repeat(400)));
    let failed = open(&cli, &cli.target(json!({}))).await.err().unwrap();
    assert_eq!(failed, format!("{}\u{2026}", "z".repeat(299)));
}

#[tokio::test(flavor = "multi_thread")]
async fn colour_codes_are_taken_out_and_secrets_hidden_once_more() {
    let cli = Cli::new();
    let target = cli.target(json!({}));
    let line = async |mode: &str, secret: &str| {
        cli.mode(&format!("{mode}; exit 2"));
        doctor_of(&cli, &target, &secrets_of(secret), 30_000).await.1
    };
    let got = line("printf '\\033[1;31mnot logged in\\033[0m\\n' >&2", "x1").await;
    assert_eq!(got, "not logged in");
    let got = line("printf '\\033[0m\\n\\007\\nsecond line\\n' >&2", "x1").await;
    assert_eq!(got, "second line");
    let got = line("printf '\\033[0m\\n' >&2; echo on standard output", "x1").await;
    assert_eq!(got, "on standard output");
    let got = line("printf 'token pass\\tword here\\n' >&2", "pass word").await;
    assert_eq!(got, "token [hidden] here");
    let got = line("printf 'not logged in\\r\\nsecond line\\r\\n' >&2", "x1").await;
    assert_eq!(got, "not logged in");
    let got = line("printf 'reason\\t\\nsecond\\n' >&2", "x1").await;
    assert_eq!(got, "reason");
    let got = line("printf 'token pass\\033[31mword here\\n' >&2", "password").await;
    assert_eq!(got, "token [hidden] here");
    // No colour code: it has no end, or an end that is no "m".
    let got = line("printf 'a \\033[31 b \\033[1K c\\n' >&2", "x1").await;
    assert_eq!(got, "a  [31 b  [1K c");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_cannot_start_skips_the_target() {
    let cli = Cli::new();
    let program = cli.dir.path("broken");
    std::fs::write(&program, "#!/no/such/interpreter\n").unwrap();
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&program, mode).unwrap();
    let failed = open(&cli, &cli.target(json!({ "program": program }))).await;
    let failed = failed.err().unwrap();
    assert!(failed.starts_with("could not start the program: "), "{failed}");
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_ping_nothing_runs_and_doctor_leaves_open_its_ping() {
    let cli = Cli::new();
    let target = cli.target(json!({ "ping": null }));
    open(&cli, &target).await.unwrap();
    let found = (true, "program found".to_owned());
    assert_eq!(doctor(&cli, &target, 30_000).await, found);
    assert_eq!(probe(&cli, &target).await, None);
    assert!(cli.runs().is_empty());
    // `ksproxy doctor` opens with `checking`: the check runs the ping, not the open.
    let (_stop, stop) = watch::channel(false);
    let target = cli.target(json!({}));
    let env = cli.env();
    assert!(open_with(&target, &env, &secrets(), stop, true).await.is_ok());
    assert!(cli.runs().is_empty());
    assert_eq!(doctor(&cli, &target, 30_000).await, (true, "ping passed".to_owned()));
    assert_eq!(cli.runs().len(), 1);
    cli.mode("echo \"refused token $SHOP_TOKEN here\" >&2; exit 4");
    let got = doctor(&cli, &target, 30_000).await;
    assert_eq!(got, (false, "refused token [hidden] here".to_owned()));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_health_check_gets_the_line_and_the_texts_of_down_and_up() {
    let cli = Cli::new();
    let target = cli.target(json!({ "pingEvery": 60 }));
    let opened = opened(&target);
    assert_eq!(CommandKind.probe_every(&opened), ProbeEvery::Seconds(60));
    assert_eq!(CommandKind.up_message(&opened).as_deref(), Some("the ping passed"));
    assert_eq!(probe(&cli, &target).await.as_deref(), Some("up"));
    cli.mode("echo gone >&2; exit 1");
    let state = probe(&cli, &target).await.unwrap();
    assert_eq!(state, "ping: gone");
    assert_eq!(CommandKind.down_message(&target, &state, &opened), "gone");
    cli.mode("echo up; exit 1");
    assert_eq!(probe(&cli, &target).await.as_deref(), Some("ping: up"));
    let service = "the call service is not answering";
    assert_eq!(CommandKind.down_message(&target, "down", &opened), service);

    let plain = cli.target(json!({ "ping": null }));
    let plain = self::opened(&plain);
    assert_eq!(CommandKind.probe_every(&plain), ProbeEvery::Never);
    assert_eq!(CommandKind.up_message(&plain), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_ping_has_a_time_limit_and_keeps_to_the_output_limit() {
    let cli = Cli::new();
    let target = cli.target(json!({}));
    cli.mode("exec sleep 60");
    let got = doctor(&cli, &target, 300).await;
    assert_eq!(got, (false, "the ping did not finish within 0.27 seconds".to_owned()));
    cli.mode("echo waiting for the server >&2; exec sleep 60");
    let got = doctor(&cli, &target, 2000).await;
    assert_eq!(got, (false, "waiting for the server".to_owned()));
    let flood = (false, "the ping printed more than the output limit".to_owned());
    cli.mode("exec yes ''");
    assert_eq!(doctor(&cli, &target, 30_000).await, flood);
    // It ends with 0 at once and leaves a child of its group that goes on printing.
    cli.mode("(sleep 0.05; exec yes '') &");
    assert_eq!(doctor(&cli, &target, 30_000).await, flood);
    cli.mode("");
    assert_eq!(doctor(&cli, &target, 30_000).await, (true, "ping passed".to_owned()));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unfinished_last_line_of_a_cut_off_ping_is_not_shown() {
    let cli = Cli::new();
    let target = cli.target(json!({}));
    let part = &SECRET[..12];
    cli.mode(&format!("printf 'token {part}' >&2; exec sleep 60"));
    let got = doctor(&cli, &target, 1500).await;
    assert_eq!(got.1, "the ping did not finish within 1.35 seconds");
    cli.mode(&format!("printf 'waiting\\ntoken {part}' >&2; exec sleep 60"));
    assert_eq!(doctor(&cli, &target, 1500).await.1, "waiting");
    cli.mode("printf 'no newline at the end' >&2; exit 2");
    assert_eq!(doctor(&cli, &target, 30_000).await.1, "no newline at the end");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_ends_the_ping_of_open() {
    let cli = Cli::new();
    cli.mode("exec sleep 60");
    let (target, env, secrets) = (cli.target(json!({})), cli.env(), secrets());
    let (stop, stopped) = watch::channel(false);
    let began = Instant::now();
    let (opened, ()) = tokio::join!(open_with(&target, &env, &secrets, stopped, false), async {
        wait_for("run of the ping", || cli.runs().len() == 1).await;
        stop.send(true).unwrap();
    });
    // Node's `{ ok: false, late: true }`: the core says nothing of it.
    assert!(opened.err().unwrap().late);
    assert!(began.elapsed() < Duration::from_secs(20));
    wait_for("end of the ping", || !alive(cli.runs()[0])).await;
}

/// The health check: its stop, which a reconnect or the end of `start` fires, ends the ping that runs.
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_ends_the_ping_of_the_health_check() {
    let cli = Cli::new();
    cli.mode("exec sleep 60");
    let target = cli.target(json!({}));
    let (env, secrets, opened) = (cli.env(), secrets(), opened(&target));
    let (stop, stopped) = watch::channel(false);
    let ctx = CheckCtx {
        env: &env,
        secrets: &secrets,
        time_limit: Duration::from_secs(30),
        stop: stopped,
        opened: &opened,
        extra_ca_bundle: None,
    };
    let began = Instant::now();
    let (state, ()) = tokio::join!(CommandKind.probe(&target, ctx), async {
        wait_for("run of the ping", || cli.runs().len() == 1).await;
        stop.send_replace(true);
    });
    // Well before the time limit of a ping, 30 seconds.
    assert!(began.elapsed() < Duration::from_secs(20));
    assert!(state.unwrap().starts_with("ping: "));
    wait_for("end of the ping", || !alive(cli.runs()[0])).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn two_pings_of_one_target_never_run_side_by_side() {
    let cli = Cli::new();
    cli.mode("exec sleep 60");
    let target = cli.target(json!({}));
    let ((), both) = tokio::join!(
        async {
            wait_for("first ping", || cli.runs().len() == 1).await;
            tokio::time::sleep(Duration::from_millis(300)).await;
            assert_eq!(cli.runs().len(), 1);
        },
        async { tokio::join!(doctor(&cli, &target, 800), doctor(&cli, &target, 800)) },
    );
    assert!(!both.0.0 && !both.1.0);
    assert_eq!(cli.runs().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ping_that_cannot_run_at_all_says_so() {
    let cli = Cli::new();
    let state = cli.state.path("state");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(format!("{state}/run"), "").unwrap();
    let failed = open(&cli, &cli.target(json!({}))).await.err().unwrap();
    assert_eq!(failed, "the ping could not run");
    // Words that cannot be read are not run either.
    let target = cli.target(json!({ "ping": "say 'x'" }));
    let got = doctor(&cli, &target, 30_000).await;
    assert_eq!(got, (false, "the ping could not run".to_owned()));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_ping_example_of_the_page_of_the_kind_passes_and_fails_as_it_says() {
    let page = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../docs/kinds/command.md");
    let page = std::fs::read_to_string(page).unwrap();
    let after = &page[page.find("\n## Ping").unwrap()..];
    let block = after.split("```json\n").nth(1).unwrap().split("\n```").next().unwrap();
    let mut entry = ksp_base::js::parse(block).unwrap();
    let cli = Cli::new();
    entry["program"] = "/bin/sh".into();
    let mut args = vec![Value::from(cli.dir.path("cli.sh"))];
    args.extend(entry["args"].as_array().unwrap().clone());
    entry["args"] = args.into();
    // The inventory turns a `from` into this before a kind sees it.
    entry["env"] = json!({ "SHOP_TOKEN": { "fromEnv": "SHOP_SECRET" } });
    entry["allow"] = json!(["usage *"]);
    let target = validate(&entry).unwrap();
    open(&cli, &target).await.unwrap();
    assert_eq!(cli.read("argv"), "--region\neu\nstatus\n--quick\n");
    cli.mode("echo not logged in >&2; exit 1");
    assert_eq!(open(&cli, &target).await.err().unwrap(), "not logged in");
    assert_eq!(CommandKind.probe_every(&opened(&target)), ProbeEvery::Seconds(60));
}
