//! `open`, `perform`, `probe` and the doctor check of the kind sqlite with a stand-in sqlite3, here and on a server.

use ksp_base::traits::{Boxed, Kind, Opened, Performed, RecordCtx, Stop, Tunnel};
use ksp_base::{Env, Object};
use ksp_sql::sqlite::{NOT_ON_SERVER, OWN_FILES, Sqlite};
use serde_json::{Value, json};
use std::fs;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[path = "common/client.rs"]
mod client;
use client::{Client, SOON, dropped, stopped, target};

const VERSION: &str = "3.45.1 2024-01-30 16:01:20\n";

struct Setup {
    client: Client,
    target: Object,
    file: String,
}

fn setup(more: Value) -> Setup {
    let client = Client::new("sqlite3", "KSPROXY_SQLITE3");
    client.put("version", VERSION);
    client.put("out", "1\n");
    client.put("shop.db", "x");
    let file = format!("{}/shop.db", client.dir);
    let mut entry =
        json!({"name": "shop", "file": file, "allow": ["select ...", ". tables ...", "select readfile(*)"]});
    for (key, value) in more.as_object().cloned().unwrap_or_default() {
        entry[key] = value;
    }
    let target = target(&Sqlite, entry);
    Setup { client, target, file }
}

fn record(client: &Client, opened: &Opened) -> Object {
    let ctx = RecordCtx {
        env: &client.env,
        selected: &[],
        secret_files: &[],
        reviewed: true,
    };
    Sqlite.record(opened, &ctx)
}

#[tokio::test]
async fn open_checks_the_file_and_the_version() {
    let Setup { client, target, .. } = setup(json!({}));
    let secrets = Env::new();
    let opened = Sqlite.open(&target, client.open_ctx(&secrets)).await.expect("open");
    assert_eq!(opened.extras["program"], Value::from(client.program.clone()));
    let runs = client.runs();
    assert_eq!(runs[0].0, ["-init", "/dev/null", "--version"]);
    // HOME is the empty working folder of the run.
    assert!(runs[0].1["HOME"].contains("/state/run/"));
    let record = record(&client, &opened);
    assert_eq!(record["state"], "up");
    assert!(record["review"] == true && record["protected"].as_array().is_some_and(|p| !p.is_empty()));
    for (version, problem) in [
        (
            "3.36.0 2021\n",
            "sqlite3 3.37 or later is needed for -safe (found 3.36.0)",
        ),
        ("junk\n", "sqlite3 3.37 or later is needed for -safe (found no version)"),
        ("3x\n", "sqlite3 3.37 or later is needed for -safe (found no version)"),
    ] {
        client.put("version", version);
        let failed = Sqlite.open(&target, client.open_ctx(&secrets)).await.expect_err("old");
        assert_eq!(failed.error, problem);
    }
    client.put("version-code", "3");
    client.put("version", "");
    let failed = Sqlite
        .open(&target, client.open_ctx(&secrets))
        .await
        .expect_err("failed");
    assert_eq!(failed.error, "sqlite3 --version exited with code 3");
}

#[tokio::test]
async fn open_refuses_a_file_that_is_ksproxys_own_and_a_list_that_is_not_complete() {
    let Setup { client, target, .. } = setup(json!({}));
    let secrets = Env::new();
    let mut ctx = client.open_ctx(&secrets);
    ctx.secret_files_problem = Some("the other inventories cannot be read");
    let failed = Sqlite.open(&target, ctx).await.expect_err("not complete");
    assert_eq!(failed.error, "the other inventories cannot be read");
    let own = client::target(
        &Sqlite,
        json!({"name": "own", "file": format!("{}/state/x.db", client.dir), "allow": ["select 1"]}),
    );
    let failed = Sqlite.open(&own, client.open_ctx(&secrets)).await.expect_err("own");
    assert_eq!(failed.error, OWN_FILES);
    assert!(client.runs().is_empty());
}

#[tokio::test]
async fn perform_gives_the_statement_on_standard_input() {
    let Setup { client, target, file } = setup(json!({}));
    let secrets = Env::new();
    let opened = Sqlite.open(&target, client.open_ctx(&secrets)).await.expect("open");
    let record = record(&client, &opened);
    client.runs();
    client.put("out", "a|b\n");
    let statement = "select  'a  b'; ";
    let input = Value::from(statement);
    let decided = Sqlite.decide(&record, &input, &client.env);
    let done = Sqlite
        .perform(&record, &decided, client.call_ctx(&secrets, &input, &opened))
        .await
        .expect("run");
    assert_eq!((done.exit_code, done.stdout.as_str()), (Some(0), "a|b\n"));
    assert_eq!(client.input(), statement);
    let runs = client.runs();
    assert_eq!(
        runs[0].0,
        [
            "-init",
            "/dev/null",
            "-safe",
            "-bail",
            "-batch",
            "-readonly",
            file.as_str()
        ]
    );
    // A rule that names a function of the fixed lists runs without -safe.
    let input = Value::from("select readfile('x')");
    let decided = Sqlite.decide(&record, &input, &client.env);
    assert!(decided.is_allowed());
    Sqlite
        .perform(&record, &decided, client.call_ctx(&secrets, &input, &opened))
        .await
        .expect("run");
    assert!(!client.runs()[0].0.contains(&"-safe".to_owned()));
}

/// The file becomes a link into ksproxy's own folder after open: a review can wait between decide and perform.
#[tokio::test]
async fn a_file_swapped_for_a_link_is_guarded_at_decide_perform_and_probe() {
    let Setup { client, target, file } = setup(json!({}));
    let secrets = Env::new();
    let opened = Sqlite.open(&target, client.open_ctx(&secrets)).await.expect("open");
    let record = record(&client, &opened);
    client.runs();
    let input = Value::from("select 1");
    let decided = Sqlite.decide(&record, &input, &client.env);
    assert!(decided.is_allowed());
    assert_eq!(
        Sqlite
            .probe(&record, client.check_ctx(&secrets, &opened))
            .await
            .as_deref(),
        Some("up")
    );
    client.runs();
    client.put("state/inside", "x");
    fs::remove_file(&file).expect("the file");
    std::os::unix::fs::symlink(format!("{}/state/inside", client.dir), &file).expect("a link");
    let done = Sqlite
        .perform(&record, &decided, client.call_ctx(&secrets, &input, &opened))
        .await
        .expect("run");
    assert_eq!(
        (done.exit_code, done.stderr),
        (Some(1), format!("{OWN_FILES}; sqlite3 did not run"))
    );
    let refused = Sqlite.decide(&record, &input, &client.env).to_json();
    assert_eq!(refused["short"], "ksproxy files");
    assert_eq!(
        Sqlite
            .probe(&record, client.check_ctx(&secrets, &opened))
            .await
            .as_deref(),
        Some(OWN_FILES)
    );
    assert!(client.runs().is_empty());
}

#[tokio::test]
async fn probe_and_doctor_run_select_1_here() {
    let Setup { client, target, .. } = setup(json!({}));
    let secrets = Env::new();
    let opened = Sqlite.open(&target, client.open_ctx(&secrets)).await.expect("open");
    let record = record(&client, &opened);
    let check = Sqlite.doctor(client.check_ctx(&secrets, &opened)).await;
    assert_eq!((check.ok, check.detail.as_str()), (true, "select 1 answered"));
    assert_eq!(client.input(), "select 1");
    client.put("out", "2\n");
    let check = Sqlite.doctor(client.check_ctx(&secrets, &opened)).await;
    assert_eq!(check.detail, "sqlite3 gave an answer that was not as expected");
    client.put("err", "Error: unable to open database file\nmore\n");
    client.put("code", "1");
    let check = Sqlite.doctor(client.check_ctx(&secrets, &opened)).await;
    assert_eq!(check.detail, "Error: unable to open database file");
    assert_eq!(
        Sqlite
            .probe(&record, client.check_ctx(&secrets, &opened))
            .await
            .as_deref(),
        Some("down")
    );
    client.put("sleep", "");
    let mut ctx = client.check_ctx(&secrets, &opened);
    ctx.time_limit = Duration::from_millis(100);
    assert_eq!(Sqlite.doctor(ctx).await.detail, "timed out");
    // An entry without the program of open, which the doctor check never gets here, is not ok.
    let bare = Opened {
        target: target.clone(),
        ..Opened::default()
    };
    assert!(!Sqlite.doctor(client.check_ctx(&secrets, &bare)).await.ok);
}

#[tokio::test]
async fn a_call_that_is_dropped_ends_its_client_and_leaves_no_folder() {
    let Setup { client, target, .. } = setup(json!({}));
    let secrets = Env::new();
    let opened = Sqlite.open(&target, client.open_ctx(&secrets)).await.expect("open");
    let record = record(&client, &opened);
    let input = Value::from("select 1");
    let decided = Sqlite.decide(&record, &input, &client.env);
    let run = Sqlite.perform(&record, &decided, client.call_ctx(&secrets, &input, &opened));
    assert!(dropped(&client, run).await);
}

/// What a run on the server gives: the exit code, stdout, stderr and whether the time limit stopped it, or why the
/// route failed.
type Answer = Result<(i32, &'static str, &'static str, bool), String>;

/// The last server of a route: the words and the input of each run, and what it answers in turn.
#[derive(Default)]
struct Server {
    ran: Mutex<Vec<(Vec<String>, String)>>,
    /// The limits and the stop of each run.
    given: Mutex<Vec<(Duration, usize, Stop)>>,
    /// Whether each run was to be killed at its limit.
    killed: Mutex<Vec<bool>>,
    /// The next runs write more than the limit lets through.
    truncated: std::sync::atomic::AtomicBool,
    answers: Mutex<Vec<Answer>>,
}

impl Tunnel for Server {
    fn run<'a>(
        &'a self,
        words: &'a [String],
        input: &'a [u8],
        time_limit: Duration,
        max_bytes: usize,
        stop: Stop,
        kill_at_limit: bool,
    ) -> Boxed<'a, Result<Performed, String>> {
        self.killed.lock().expect("the flags").push(kill_at_limit);
        self.ran
            .lock()
            .expect("the runs")
            .push((words.to_vec(), String::from_utf8_lossy(input).into_owned()));
        self.given
            .lock()
            .expect("the limits")
            .push((time_limit, max_bytes, stop));
        let answer = self.answers.lock().expect("the answers").remove(0);
        let truncated = self.truncated.load(std::sync::atomic::Ordering::Relaxed);
        Box::pin(async move {
            answer.map(|(code, out, err, timed_out)| Performed {
                exit_code: Some(code),
                stdout: out.to_owned(),
                stderr: err.to_owned(),
                http_status: None,
                timed_out,
                truncated,
                cut_off: truncated,
                own_stderr: false,
            })
        })
    }
}

#[tokio::test]
async fn a_file_on_a_server_is_read_by_the_sqlite3_of_that_server() {
    let Setup { client, target, file } = setup(json!({}));
    let secrets = Env::new();
    let server = Arc::new(Server::default());
    let tunnel: Arc<dyn Tunnel> = server.clone();
    let mut ctx = client.open_ctx(&secrets);
    ctx.tunnel = Some(tunnel.clone());
    let mut opened = Sqlite.open(&target, ctx).await.expect("open");
    opened.tunnel = Some(tunnel);
    let record = record(&client, &opened);
    assert!(record["onServer"] == true && !record.contains_key("protected") && !record.contains_key("program"));
    let input = Value::from("select 2");
    let decided = Sqlite.decide(&record, &input, &client.env);
    server
        .answers
        .lock()
        .expect("the answers")
        .push(Ok((0, "2\n", "", false)));
    let done = Sqlite
        .perform(&record, &decided, client.call_ctx(&secrets, &input, &opened))
        .await
        .expect("run");
    assert_eq!(done.stdout, "2\n");
    let (words, sent) = server.ran.lock().expect("the runs")[0].clone();
    assert_eq!(
        words,
        [
            "sqlite3",
            "-init",
            "/dev/null",
            "-safe",
            "-bail",
            "-batch",
            "-readonly",
            file.as_str()
        ]
    );
    assert_eq!(sent, "select 2");
    // A run that the time limit stopped has no stderr.
    server
        .answers
        .lock()
        .expect("the answers")
        .push(Ok((255, "", "the route failed", true)));
    let done = Sqlite
        .perform(&record, &decided, client.call_ctx(&secrets, &input, &opened))
        .await
        .expect("run");
    assert!(done.timed_out && done.stderr.is_empty());
    assert!(client.runs().is_empty());

    let answers = |list: Vec<Answer>| {
        *server.answers.lock().expect("the answers") = list;
    };
    answers(vec![Ok((0, VERSION, "", false)), Ok((0, "1\n", "", false))]);
    assert!(Sqlite.doctor(client.check_ctx(&secrets, &opened)).await.ok);
    for (answer, detail) in [
        (
            Ok((127, "", "bash: sqlite3: command not found\n", false)),
            NOT_ON_SERVER,
        ),
        (Ok((127, "", "ssh: not found\n", false)), "ssh: not found"),
        (Ok((0, "", "", true)), "the version check of sqlite3 timed out"),
        (
            Err("the connection to this target is down".to_owned()),
            "the connection to this target is down",
        ),
    ] {
        answers(vec![answer]);
        assert_eq!(Sqlite.doctor(client.check_ctx(&secrets, &opened)).await.detail, detail);
    }
    answers(vec![Ok((0, VERSION, "", false)), Err("gone".to_owned())]);
    assert_eq!(Sqlite.doctor(client.check_ctx(&secrets, &opened)).await.detail, "gone");
    answers(vec![Err("gone".to_owned())]);
    assert_eq!(
        Sqlite
            .probe(&record, client.check_ctx(&secrets, &opened))
            .await
            .as_deref(),
        Some("down")
    );
}

/// What a run on this machine passes on and gives back: the limits, the stop and the two cuts.
#[tokio::test]
async fn a_run_here_keeps_the_limits_and_the_stop_of_the_call() {
    let Setup { client, target, .. } = setup(json!({}));
    let secrets = Env::new();
    let opened = Sqlite.open(&target, client.open_ctx(&secrets)).await.expect("open");
    let record = record(&client, &opened);
    let input = Value::from("select 1");
    let decided = Sqlite.decide(&record, &input, &client.env);
    let perform = || Sqlite.perform(&record, &decided, client.call_ctx(&secrets, &input, &opened));
    client.put("out", &"x".repeat(4000));
    let done = perform().await.expect("run");
    assert!(done.truncated && done.stdout.len() <= 1024 && !done.cut_off && !done.timed_out);
    // The client that wrote too much is stopped, so what it says on stderr is looked at with a short answer.
    client.put("out", "1\n");
    client.put("err", "a warning\n");
    assert_eq!(perform().await.expect("run").stderr, "a warning\n");
    client.put("hold", "");
    assert!(perform().await.expect("run").cut_off);
    client.remove("hold");

    client.put("sleep", "");
    let mut ctx = client.call_ctx(&secrets, &input, &opened);
    ctx.time_limit = Duration::from_millis(300);
    let began = std::time::Instant::now();
    let done = Sqlite.perform(&record, &decided, ctx).await.expect("run");
    assert!(done.timed_out && began.elapsed() < SOON);

    let mut ctx = client.call_ctx(&secrets, &input, &opened);
    // A limit that would outlast the hung client, so only the stop can end the run.
    ctx.time_limit = Duration::from_secs(600);
    client.remove("pid");
    let (done, soon) = stopped(&client, Sqlite.perform(&record, &decided, ctx)).await;
    assert!(done.is_ok() && soon);
}

#[tokio::test]
async fn open_probe_and_doctor_end_at_their_limit_and_at_the_stop() {
    let Setup { client, target, .. } = setup(json!({}));
    let secrets = Env::new();
    let opened = Sqlite.open(&target, client.open_ctx(&secrets)).await.expect("open");
    // The version check has a limit of its own.
    client.put("sleep-version", "");
    let began = std::time::Instant::now();
    let failed = Sqlite
        .open(&target, client.open_ctx(&secrets))
        .await
        .expect_err("no answer");
    assert_eq!(failed.error, "the version check of sqlite3 timed out");
    assert!(began.elapsed() < SOON);

    let mut ctx = client.check_ctx(&secrets, &opened);
    ctx.time_limit = Duration::from_secs(600);
    client.remove("pid");
    let (check, soon) = stopped(&client, Sqlite.doctor(ctx)).await;
    assert!(!check.ok && soon);
}

#[tokio::test]
async fn a_probe_ends_at_the_stop() {
    let Setup { client, target, .. } = setup(json!({}));
    let secrets = Env::new();
    let opened = Sqlite.open(&target, client.open_ctx(&secrets)).await.expect("open");
    let record = record(&client, &opened);
    let (state, soon) = stopped(&client, Sqlite.probe(&record, client.check_ctx(&secrets, &opened))).await;
    assert!(state.as_deref() == Some("down") && soon);
}

#[tokio::test]
async fn open_ends_at_the_stop() {
    let Setup { client, target, .. } = setup(json!({}));
    let secrets = Env::new();
    client.put("sleep-version", "");
    let open = Sqlite.open(&target, client.open_ctx(&secrets));
    let stop = async {
        client.sleeping().await;
        client.stop_now();
        std::time::Instant::now()
    };
    let (failed, stopped_at) = tokio::join!(open, stop);
    assert_eq!(
        failed.expect_err("stopped").error,
        "the version check of sqlite3 stopped"
    );
    // The limit of the version check, 5 s from the start, would say the same: only the time since the stop differs.
    assert!(stopped_at.elapsed() < Duration::from_secs(4));
}

#[tokio::test]
async fn a_run_on_the_server_gets_the_limits_and_the_stop_of_the_call() {
    let Setup { client, target, .. } = setup(json!({}));
    let secrets = Env::new();
    let server = Arc::new(Server::default());
    let opened = Opened {
        target: target.clone(),
        tunnel: Some(server.clone()),
        ..Opened::default()
    };
    let record = record(&client, &opened);
    let input = Value::from("select 1");
    let decided = Sqlite.decide(&record, &input, &client.env);
    server
        .answers
        .lock()
        .expect("the answers")
        .extend([Ok((0, "1\n", "", false)), Ok((0, "1\n", "", false))]);
    let mut ctx = client.call_ctx(&secrets, &input, &opened);
    ctx.time_limit = Duration::from_secs(42);
    ctx.max_bytes = 4321;
    Sqlite.perform(&record, &decided, ctx).await.expect("run");
    Sqlite.probe(&record, client.check_ctx(&secrets, &opened)).await;
    let given = server.given.lock().expect("the limits");
    assert_eq!((given[0].0, given[0].1), (Duration::from_secs(42), 4321));
    assert_eq!((given[1].0, given[1].1), (Duration::from_secs(10), 16384));
    assert!(given.iter().all(|(_, _, stop)| !*stop.borrow()));
    client.stop_now();
    assert!(
        given.iter().all(|(_, _, stop)| *stop.borrow()),
        "the stop of the call, not another"
    );
}

fn record_with(client: &Client, opened: &Opened, secret_files: &[String]) -> Object {
    let ctx = RecordCtx {
        env: &client.env,
        selected: &[],
        secret_files,
        reviewed: false,
    };
    Sqlite.record(opened, &ctx)
}

/// A file that another part of the inventory keeps from agents: open refuses it, and so do perform and probe by the
/// `protected` list of the record.
#[tokio::test]
async fn a_secret_file_is_guarded_at_open_perform_and_probe() {
    let Setup { client, target, file } = setup(json!({}));
    let secrets = Env::new();
    let files = [file.clone()];
    let mut ctx = client.open_ctx(&secrets);
    ctx.secret_files = &files;
    assert_eq!(
        Sqlite.open(&target, ctx).await.expect_err("a secret file").error,
        OWN_FILES
    );
    let opened = Sqlite.open(&target, client.open_ctx(&secrets)).await.expect("open");
    let record = record_with(&client, &opened, &files);
    client.runs();
    let input = Value::from("select 1");
    let decided = Sqlite.decide(&record_with(&client, &opened, &[]), &input, &client.env);
    let done = Sqlite
        .perform(&record, &decided, client.call_ctx(&secrets, &input, &opened))
        .await
        .expect("run");
    assert_eq!(done.stderr, format!("{OWN_FILES}; sqlite3 did not run"));
    assert_eq!(
        Sqlite
            .probe(&record, client.check_ctx(&secrets, &opened))
            .await
            .as_deref(),
        Some(OWN_FILES)
    );
    assert!(client.runs().is_empty());
}

/// A link that lies in ksproxy's own folder and points out of it: the path as written is guarded too.
#[tokio::test]
async fn a_link_inside_the_own_folder_is_refused_by_its_written_path() {
    let Setup { client, file, .. } = setup(json!({}));
    let secrets = Env::new();
    let link = format!("{}/state/link.db", client.dir);
    std::os::unix::fs::symlink(&file, &link).expect("a link");
    let target = client::target(&Sqlite, json!({"name": "shop", "file": link, "allow": ["select 1"]}));
    assert_eq!(
        Sqlite
            .open(&target, client.open_ctx(&secrets))
            .await
            .expect_err("own")
            .error,
        OWN_FILES
    );
    assert!(client.runs().is_empty());
}

#[tokio::test]
async fn probe_and_the_doctor_check_run_with_safe_and_read_only() {
    let Setup { client, target, file } = setup(json!({}));
    let secrets = Env::new();
    let opened = Sqlite.open(&target, client.open_ctx(&secrets)).await.expect("open");
    let record = record(&client, &opened);
    client.runs();
    let fixed = [
        "-init",
        "/dev/null",
        "-safe",
        "-bail",
        "-batch",
        "-readonly",
        file.as_str(),
    ];
    Sqlite.probe(&record, client.check_ctx(&secrets, &opened)).await;
    assert_eq!(client.runs()[0].0, fixed);
    Sqlite.doctor(client.check_ctx(&secrets, &opened)).await;
    assert_eq!(client.runs()[0].0, fixed);
}

/// Only a shell on a server says so: here the first line of the client is shown.
#[tokio::test]
async fn a_local_sqlite3_that_ends_with_127_is_not_told_as_missing_on_a_server() {
    let Setup { client, target, .. } = setup(json!({}));
    let secrets = Env::new();
    client.put("version-code", "127");
    client.put("version-err", "sqlite3: not found\n");
    let failed = Sqlite.open(&target, client.open_ctx(&secrets)).await.expect_err("127");
    assert_eq!(failed.error, "sqlite3: not found");
}

#[tokio::test]
async fn a_cut_answer_of_a_server_is_told_as_cut() {
    let Setup { client, target, .. } = setup(json!({}));
    let secrets = Env::new();
    let server = Arc::new(Server::default());
    server.truncated.store(true, std::sync::atomic::Ordering::Relaxed);
    let opened = Opened {
        target: target.clone(),
        tunnel: Some(server.clone()),
        ..Opened::default()
    };
    let record = record(&client, &opened);
    let input = Value::from("select 1");
    let decided = Sqlite.decide(&record, &input, &client.env);
    server
        .answers
        .lock()
        .expect("the answers")
        .push(Ok((0, "1\n", "", false)));
    let done = Sqlite
        .perform(&record, &decided, client.call_ctx(&secrets, &input, &opened))
        .await
        .expect("run");
    assert!(done.truncated && done.cut_off);
}

// Node kills sqlite3 of a call and of the doctor check at the limit; `--version` of open and the probe of a running
// start get SIGTERM, as they have no timer of their own in Node.
#[tokio::test]
async fn sqlite3_of_a_call_and_of_the_check_is_killed_and_that_of_open_and_of_the_probe_is_asked_to_end() {
    let Setup { client, target, .. } = setup(json!({}));
    let secrets = Env::new();
    let opened = Sqlite.open(&target, client.open_ctx(&secrets)).await.expect("open");
    let record = record(&client, &opened);
    client.endless();
    let limit = Duration::from_secs(2);

    let input = Value::from("select 1");
    let decided = Sqlite.decide(&record, &input, &client.env);
    let mut ctx = client.call_ctx(&secrets, &input, &opened);
    ctx.time_limit = limit;
    let got = Sqlite.perform(&record, &decided, ctx).await.expect("a result");
    assert!(got.timed_out, "{}", got.stderr);
    assert_eq!(client.signals(), "start\n", "a call");

    let mut ctx = client.check_ctx(&secrets, &opened);
    ctx.time_limit = limit;
    assert!(!Sqlite.doctor(ctx).await.ok);
    assert_eq!(client.signals(), "start\n", "the check");

    // Both have a time of their own, of some seconds.
    Sqlite.probe(&record, client.check_ctx(&secrets, &opened)).await;
    assert_eq!(client.signals(), "start\nTERM\n", "the probe");
    Sqlite
        .open(&target, client.open_ctx(&secrets))
        .await
        .expect_err("no answer");
    assert_eq!(client.signals(), "start\nTERM\n", "open");
}

// On a server the run is told: a call and the doctor check are killed at the limit, the probe is not.
#[tokio::test]
async fn a_run_on_a_server_is_told_whether_it_is_killed_at_the_limit() {
    let Setup { client, target, .. } = setup(json!({}));
    let secrets = Env::new();
    let server = Arc::new(Server::default());
    let tunnel: Arc<dyn Tunnel> = server.clone();
    let mut ctx = client.open_ctx(&secrets);
    ctx.tunnel = Some(tunnel.clone());
    let mut opened = Sqlite.open(&target, ctx).await.expect("open");
    opened.tunnel = Some(tunnel);
    let record = record(&client, &opened);
    let input = Value::from("select 1");
    let decided = Sqlite.decide(&record, &input, &client.env);
    let told = || std::mem::take(&mut *server.killed.lock().expect("the flags"));
    let answers = |count| {
        let one = || Ok((0, VERSION, "", false));
        *server.answers.lock().expect("the answers") = std::iter::repeat_with(one).take(count).collect();
    };

    answers(1);
    Sqlite
        .perform(&record, &decided, client.call_ctx(&secrets, &input, &opened))
        .await
        .expect("run");
    assert_eq!(told(), [true], "a call");
    answers(2);
    Sqlite.doctor(client.check_ctx(&secrets, &opened)).await;
    assert_eq!(told(), [true, true], "the check: the version, then the question");
    answers(1);
    Sqlite.probe(&record, client.check_ctx(&secrets, &opened)).await;
    assert_eq!(told(), [false], "the probe");
}
