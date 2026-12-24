//! test/start-ids.test.js: the ids of the rows of `ksproxy start`, the STARTED rows and their rewriting in place,
//! through start itself. The audit log is fed entries by hand, and the exact bytes written to a terminal are read.

#[path = "support/agent.rs"]
mod agent;
#[path = "support/fake.rs"]
mod fake;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/term.rs"]
mod term;

use std::sync::atomic::{AtomicUsize, Ordering};

use ksp_base::{audit, js};
use ksp_start::live::{Rows, Which};
use ksp_start::signals::Signal;
use ksp_start::start::StartOptions;
use ksp_wire::log_format::parse_log_format;
use serde_json::{Value, json};
use session::World;
use term::{Shape, Term, env_of, feed, launch, launch_many, plain, project};

const ESC: &str = "\u{1b}";

fn up(n: u64) -> String {
    format!("{ESC}[{n}A\r{ESC}[2K")
}

fn down(n: u64) -> String {
    format!("{ESC}[{n}B\r")
}

fn at(n: u32) -> String {
    format!("2026-12-14T10:00:{n:02}.000Z")
}

fn clock(n: u32) -> String {
    audit::clock(Some(&at(n).into()))
}

// The row of the default layout on a terminal: the id (8 wide, blank for a row that is no call), then the columns.
fn row_of(id: &str, ts: u32, status: &str, duration: &str, command: &str) -> String {
    let line = format!(
        "{id:<8}  {}  {:<4}  {:<10}  {status:<8}  {duration:>6}  {command}",
        clock(ts),
        "ssh",
        "web1"
    );
    js::trim_end(&line).to_owned()
}

fn started(id: &str, ts: u32, command: &str) -> String {
    format!("{}\n", row_of(id, ts, "STARTED", "", command))
}

fn done(id: &str, ts: u32, command: &str) -> String {
    row_of(id, ts, "ok", "1.2s", command)
}

fn in_place(n: u64, text: &str) -> String {
    format!("{}{text}{}", up(n), down(n))
}

fn start_of(call: &str, ts: u32, command: &str) -> Value {
    json!({"kind": "ssh", "target": "web1", "decision": "allowed", "command": command, "ts": at(ts), "callId": call,
        "event": "call_start"})
}

fn end_of(call: &str, ts: u32, command: &str) -> Value {
    json!({"kind": "ssh", "target": "web1", "decision": "allowed", "command": command, "ts": at(ts), "callId": call,
        "exitCode": 0, "durationMs": 1200})
}

fn id16() -> String {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    format!("{:08x}9a8b7c6d", NEXT.fetch_add(1, Ordering::SeqCst))
}

// The id that start shows for a callId.
fn sid(call: &str) -> &str {
    &call[..8]
}

fn web() -> Value {
    json!({"ssh": [{"name": "web1", "host": "web1.example.com", "description": "web box",
        "allow": ["uptime", "fail", "cat *"]}]})
}

fn all() -> StartOptions {
    StartOptions {
        all: true,
        ..StartOptions::default()
    }
}

struct Run {
    world: World,
    term: Term,
    log: String,
}

async fn begin_with(shape: Shape, env: &[(&str, &str)], options: StartOptions) -> Run {
    let world = World::new(&web());
    let term = launch(&env_of(&world, env), options, shape, |_, _| {});
    term.begun().await;
    let log = world.state("logs/audit.log");
    Run { world, term, log }
}

async fn begin(shape: Shape) -> Run {
    begin_with(shape, &[], all()).await
}

impl Run {
    fn mark(&self) -> usize {
        self.term.out.text().len()
    }
    fn since(&self, mark: usize) -> String {
        self.term.out.text()[mark..].to_owned()
    }
    fn feed(&self, entries: &[Value]) {
        feed(&self.log, entries);
    }
    async fn longer_than(&self, mark: usize) {
        self.term.until("more", |term| term.out.text().len() > mark).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_started_row_at_once_then_its_result_in_place_under_the_same_id() {
    let run = begin(Shape::default()).await;
    let text = run.term.out.text();
    assert!(
        text.lines()
            .any(|l| l.starts_with("          ") && l.contains("  --    session     READY ")),
        "{text}"
    );
    let mark = run.mark();
    let call = id16();
    run.feed(&[start_of(&call, 1, "uptime")]);
    run.term.shows("STARTED").await;
    assert_eq!(run.since(mark), started(sid(&call), 1, "uptime"));
    run.feed(&[end_of(&call, 3, "uptime")]);
    run.term.shows(&down(1)).await;
    let wanted = started(sid(&call), 1, "uptime") + &in_place(1, &done(sid(&call), 1, "uptime"));
    assert_eq!(run.since(mark), wanted);
    let (code, _, err) = run.term.stop().await;
    assert_eq!(code, Ok(0));
    // The lifecycle rows after the table are no calls: no id. The table before them has no id column.
    let closing: Vec<&str> = err.lines().filter(|l| l.contains("CLOSING ")).collect();
    assert_eq!(closing.len(), 1);
    assert!(
        closing[0].starts_with("          ") && closing[0].contains("  --    session     CLOSING "),
        "{err}"
    );
    assert!(err.lines().any(|l| l.contains("  --    session     CLOSED ")), "{err}");
    assert!(err.lines().any(|l| l.starts_with("KIND  STATUS   NAME")), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_colour_of_a_row_takes_no_place() {
    let run = begin_with(Shape::default(), &[("NO_COLOR", "")], all()).await;
    let mark = run.mark();
    let call = id16();
    run.feed(&[start_of(&call, 1, "uptime"), end_of(&call, 2, "uptime")]);
    run.term.shows(&down(1)).await;
    let text = run.since(mark);
    let begun = started(sid(&call), 1, "uptime");
    let coloured = done(sid(&call), 1, "uptime").replacen("ok      ", &format!("{ESC}[32mok{ESC}[0m      "), 1);
    assert_eq!(text, begun + &in_place(1, &coloured));
    assert_eq!(run.term.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn two_calls_at_once_each_go_back_to_their_own_row() {
    let run = begin(Shape::default()).await;
    let mark = run.mark();
    let (a, b) = (id16(), id16());
    run.feed(&[start_of(&a, 1, "cat aa")]);
    run.term.shows("cat aa").await;
    run.feed(&[start_of(&b, 2, "cat bb")]);
    run.term.shows("cat bb").await;
    run.feed(&[end_of(&b, 3, "cat bb")]);
    run.term.shows(&down(1)).await;
    run.feed(&[end_of(&a, 4, "cat aa")]);
    run.term.shows(&down(2)).await;
    let wanted = [
        started(sid(&a), 1, "cat aa"),
        started(sid(&b), 2, "cat bb"),
        in_place(1, &done(sid(&b), 2, "cat bb")),
        in_place(2, &done(sid(&a), 1, "cat aa")),
    ];
    assert_eq!(run.since(mark), wanted.concat());
    assert_eq!(run.term.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_call_has_no_started_row_and_a_list_row_has_no_id() {
    let run = begin(Shape::default()).await;
    let mark = run.mark();
    let a = id16();
    run.feed(&[start_of(&a, 1, "uptime")]);
    run.term.shows("STARTED").await;
    let refused = id16();
    run.feed(&[
        json!({"kind": "ssh", "target": "web1", "ts": at(2), "command": "reboot", "decision": "refused",
        "short": "not on allowlist", "reason": "not on the allowlist", "callId": refused}),
    ]);
    run.term.shows("DENIED").await;
    run.feed(&[json!({"ts": at(3), "event": "list"})]);
    run.term.shows("LIST").await;
    run.feed(&[end_of(&a, 4, "uptime")]);
    run.term.shows(&down(3)).await;
    let text = run.since(mark);
    assert_eq!(text.matches("STARTED").count(), 1, "the refused call has none");
    let lines: Vec<&str> = text.split('\n').collect();
    assert_eq!(lines[0], row_of(sid(&a), 1, "STARTED", "", "uptime"));
    let denied = format!("{}  {}  ssh   web1", sid(&refused), clock(2));
    assert!(
        lines[1].starts_with(&denied) && lines[1].contains("DENIED") && lines[1].contains("reboot"),
        "{text}"
    );
    let list = format!("          {}  --    ", clock(3));
    assert!(lines[2].starts_with(&list) && lines[2].contains("LIST"), "{text}");
    assert_eq!(lines[3], in_place(3, &done(sid(&a), 1, "uptime")));
    assert_eq!(run.term.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_row_that_is_no_longer_on_the_screen_gets_a_new_row_with_the_same_id() {
    for (rows, following, stays) in [
        (Some(6), 4, true),
        (Some(6), 5, false),
        (None, 22, true),
        (None, 23, false),
    ] {
        let run = begin(Shape {
            rows,
            ..Shape::default()
        })
        .await;
        let a = id16();
        run.feed(&[start_of(&a, 1, "cat first")]);
        run.term.shows("cat first").await;
        let mark = run.mark();
        for i in 0..following {
            run.feed(&[start_of(&id16(), 2, &format!("cat n{i}"))]);
        }
        run.term.shows(&format!("cat n{}\n", following - 1)).await;
        let after = run.mark();
        run.feed(&[end_of(&a, 9, "cat first")]);
        run.longer_than(after).await;
        let result = run.since(after);
        assert_eq!(run.term.out.text()[mark..after].split('\n').count(), following + 1);
        if stays {
            assert_eq!(
                result,
                in_place(following as u64 + 1, &done(sid(&a), 1, "cat first")),
                "{rows:?} {following}"
            );
        } else {
            assert_eq!(
                result,
                format!("{}\n", done(sid(&a), 9, "cat first")),
                "{rows:?} {following}"
            );
        }
        assert_eq!(run.term.stop().await.0, Ok(0));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_resized_window_makes_the_result_a_new_row() {
    let run = begin(Shape::default()).await;
    let a = id16();
    run.feed(&[start_of(&a, 1, "uptime")]);
    run.term.shows("STARTED").await;
    run.term.signals.send(Signal::Resize);
    let mark = run.mark();
    run.feed(&[end_of(&a, 5, "uptime")]);
    run.longer_than(mark).await;
    assert_eq!(run.since(mark), format!("{}\n", done(sid(&a), 5, "uptime")));
    // A call that starts after the resize is in place again.
    let b = id16();
    run.feed(&[start_of(&b, 6, "cat bb"), end_of(&b, 7, "cat bb")]);
    run.term.shows(&format!("cat bb{ESC}")).await;
    assert!(run.term.out.text().ends_with(&in_place(1, &done(sid(&b), 6, "cat bb"))));
    assert_eq!(run.term.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn anything_else_written_through_the_rows_freezes_the_earlier_rows() {
    let world = World::new(&web());
    let env = env_of(&world, &[]);
    let term = launch(&env, all(), Shape::default(), |host, env| {
        host.rows = Some(Rows::new(&host.io, env, &host.signals, None));
    });
    term.begun().await;
    let log = world.state("logs/audit.log");
    let a = id16();
    feed(&log, &[start_of(&a, 1, "uptime")]);
    term.shows("STARTED").await;
    let rows = term.rows.clone().expect("the rows");
    rows.stream(Which::Stdout)
        .write("a question without its line end: ")
        .expect("written");
    let mark = term.out.text().len();
    feed(&log, &[end_of(&a, 4, "uptime")]);
    term.until("the result", |t| t.out.text().len() > mark).await;
    assert_eq!(term.out.text()[mark..], format!("{}\n", done(sid(&a), 4, "uptime")));
    assert_eq!(term.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_terminal_there_is_no_started_row_and_no_id() {
    let run = begin(plain()).await;
    let mark = run.mark();
    let a = id16();
    run.feed(&[start_of(&a, 1, "cat aa"), end_of(&a, 2, "cat aa")]);
    run.term.shows("cat aa").await;
    let line = &done("", 2, "cat aa")[10..];
    assert_eq!(run.since(mark), format!("{line}\n"));
    let (_, out, err) = run.term.stop().await;
    let both = format!("{out}{err}");
    assert!(!both.contains("STARTED") && !both.contains(ESC));
    assert!(out.lines().any(|l| l.contains("  --    session     READY ")));
    assert!(err.lines().any(|l| l.contains("  --    session     CLOSING ")));
}

#[tokio::test(flavor = "multi_thread")]
async fn term_dumb_gives_the_lines_of_no_terminal() {
    let run = begin_with(Shape::default(), &[("TERM", "dumb")], all()).await;
    let mark = run.mark();
    let a = id16();
    run.feed(&[start_of(&a, 1, "cat aa"), end_of(&a, 2, "cat aa")]);
    run.term.shows("cat aa").await;
    assert_eq!(run.since(mark), format!("{}\n", &done("", 2, "cat aa")[10..]));
    let (_, out, _) = run.term.stop().await;
    assert!(!out.contains("STARTED") && !out.contains(ESC));
}

fn format(pattern: &str) -> StartOptions {
    StartOptions {
        log_format: Some(parse_log_format(pattern).expect("a format")),
        ..all()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn json_lines_have_no_id_and_no_started_row() {
    for shape in [plain(), Shape::default()] {
        let world = World::new(&web());
        let term = launch(&env_of(&world, &[]), format("json"), shape, |_, _| {});
        term.shows("Leave this running").await;
        let a = id16();
        feed(
            &world.state("logs/audit.log"),
            &[
                start_of(&a, 1, "cat aa"),
                end_of(&a, 2, "cat aa"),
                json!({"ts": at(3), "event": "list"}),
            ],
        );
        term.shows(r#""event":"list""#).await;
        let (_, out, err) = term.stop().await;
        let both = format!("{out}{err}");
        let lines: Vec<Value> = both
            .lines()
            .filter(|l| l.starts_with('{'))
            .map(|l| js::parse(l).expect("json"))
            .collect();
        for line in &lines {
            let keys: Vec<&String> = line.as_object().expect("an object").keys().collect();
            assert!(!line.as_object().expect("an object").contains_key("id"), "{line:?}");
            assert_eq!(keys[0], "project");
        }
        let calls: Vec<&Value> = lines.iter().filter(|l| l["command"] == "cat aa").collect();
        assert_eq!(calls.len(), 1, "no STARTED row in json");
        assert_eq!(
            (&calls[0]["durationMs"], &calls[0]["callId"]),
            (&json!(1200), &json!(a))
        );
        assert!(!out.contains(ESC));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn id_in_a_pattern_without_a_terminal() {
    let world = World::new(&web());
    let term = launch(
        &env_of(&world, &[]),
        format("[{id}] {status} {command}"),
        plain(),
        |_, _| {},
    );
    term.shows("Leave this running").await;
    let a = id16();
    feed(
        &world.state("logs/audit.log"),
        &[start_of(&a, 1, "cat aa"), end_of(&a, 2, "cat aa")],
    );
    term.shows("cat aa").await;
    let (_, out, _) = term.stop().await;
    let wanted = format!("[{}] ok       cat aa", sid(&a));
    assert!(out.lines().any(|l| l == wanted), "{out}");
    assert!(out.lines().any(|l| l.starts_with("[        ] READY ")), "{out}");
    assert!(!out.contains(ESC));
}

#[tokio::test(flavor = "multi_thread")]
async fn id_in_a_pattern_on_a_terminal() {
    let run = begin_with(Shape::default(), &[], format("{status} {command} #{id}")).await;
    assert!(
        run.term
            .out
            .text()
            .lines()
            .any(|l| l.starts_with("READY ") && l.ends_with('#')),
        "no id for READY"
    );
    let mark = run.mark();
    let a = id16();
    run.feed(&[start_of(&a, 1, "cat aa")]);
    run.term.shows("STARTED").await;
    run.feed(&[end_of(&a, 2, "cat aa")]);
    run.term.shows(&down(1)).await;
    let id = sid(&a);
    let wanted = format!(
        "STARTED  cat aa #{id}\n{}",
        in_place(1, &format!("ok       cat aa #{id}"))
    );
    assert_eq!(run.since(mark), wanted);
    assert_eq!(run.term.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pattern_without_id_gets_no_id_column() {
    let run = begin_with(Shape::default(), &[], format("{time} {status} {command}")).await;
    let a = id16();
    run.feed(&[start_of(&a, 1, "cat aa"), end_of(&a, 2, "cat aa")]);
    run.term.shows(&down(1)).await;
    let out = run.term.out.text();
    assert!(
        out.contains(&format!("{} STARTED  cat aa\n{ESC}[1A", clock(1))),
        "{out:?}"
    );
    assert_eq!(run.term.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_whose_stdout_fails_at_a_started_row_stops_with_output_closed() {
    let run = begin(Shape::default()).await;
    run.term.out.closed.store(true, Ordering::SeqCst);
    run.feed(&[start_of(&id16(), 1, "uptime")]);
    let (code, out, err) = run.term.ended().await;
    assert_eq!(code, Ok(0));
    assert!(
        err.lines()
            .any(|l| l.contains("CLOSING") && l.ends_with("output closed")),
        "{err}"
    );
    assert!(!out.contains("STARTED"), "nothing is written after the failure");
    drop(run.world);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_whose_stdout_closes_while_a_call_runs_stops_at_its_result() {
    let run = begin(Shape::default()).await;
    let call = id16();
    run.feed(&[start_of(&call, 1, "uptime")]);
    run.term.shows("STARTED").await;
    run.term.out.closed.store(true, Ordering::SeqCst);
    run.feed(&[end_of(&call, 2, "uptime")]);
    let (code, out, err) = run.term.ended().await;
    assert_eq!(code, Ok(0));
    assert!(
        err.lines()
            .any(|l| l.contains("CLOSING") && l.ends_with("output closed")),
        "{err}"
    );
    assert!(!out.contains(" ok "), "nothing is written after the failure");
    drop(run.world);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_without_a_call_id_is_a_row_with_a_blank_id() {
    let run = begin(Shape::default()).await;
    let mark = run.mark();
    let mut old = end_of("x", 2, "cat aa");
    old.as_object_mut().expect("an entry").shift_remove("callId");
    run.feed(&[old]);
    run.term.shows("cat aa").await;
    assert_eq!(run.since(mark), format!("{}\n", done("", 2, "cat aa")));
    assert_eq!(run.term.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_start_without_a_call_id_makes_no_started_row() {
    let run = begin(Shape::default()).await;
    let mark = run.mark();
    let mut start = start_of("x", 1, "uptime");
    start.as_object_mut().expect("an entry").shift_remove("callId");
    run.feed(&[start]);
    let ended = id16();
    run.feed(&[end_of(&ended, 2, "cat aa")]);
    run.term.shows("cat aa").await;
    assert_eq!(run.since(mark), format!("{}\n", done(sid(&ended), 2, "cat aa")));
    assert_eq!(run.term.stop().await.0, Ok(0));
}

// An ssh server and an MCP server with one tool.
fn world_with_mcp() -> World {
    let mut inventory = web();
    let world = World::new(&inventory);
    let server = world.folder.script("mcp", agent::MCP);
    inventory["mcp"] = json!([{"name": "loc", "command": [server], "allow": ["get_issue"]}]);
    std::fs::write(world.folder.at("c/inventory.json"), js::stringify(&inventory)).expect("written");
    world
}

async fn begin_mcp(shape: Shape) -> Run {
    let world = world_with_mcp();
    let options = StartOptions { verbose: true, ..all() };
    let term = launch(&env_of(&world, &[]), options, shape, |_, _| {});
    term.begun().await;
    let log = world.state("logs/audit.log");
    Run { world, term, log }
}

async fn call_get_issue(run: &Run) {
    let env = env_of(&run.world, &[]);
    let answer = agent::call(
        &env,
        "mcp_call",
        json!({"target": "loc", "tool": "get_issue", "arguments": {}}),
    )
    .await;
    assert!(!answer.is_error, "{}", answer.text);
}

// The lines of -v on stderr that came after `mark`, once none comes for a while.
async fn verbose_lines(run: &Run, mark: usize) -> Vec<String> {
    let mut last = 0;
    loop {
        run.term
            .until("the lines of -v", |term| term.err.text().len() > mark)
            .await;
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        let size = run.term.err.text().len();
        if size == last {
            break;
        }
        last = size;
    }
    let text = run.term.err.text();
    text[mark..]
        .split('\n')
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

// The rows up that the result of `call` went.
fn rows_up(out: &str, call: &str) -> Vec<usize> {
    let tail = format!("A\r{ESC}[2K{} ", sid(call));
    out.match_indices(&tail)
        .map(|(at, _)| {
            let before = &out[..at];
            let digits = before.rsplit('[').next().expect("a count");
            digits.parse().expect("a number")
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn two_terminals_count_their_own_rows_and_one_terminal_counts_both() {
    const COLUMNS: usize = 60;
    let mut results = Vec::new();
    for (out_device, err_device) in [(1, 2), (3, 3)] {
        // Narrow, so that the long lines of -v wrap (a row of the table still fits).
        let run = begin_mcp(Shape {
            columns: COLUMNS as u64,
            rows: Some(200),
            out_device: Some(out_device),
            err_device: Some(err_device),
            ..Shape::default()
        })
        .await;
        let a = id16();
        run.feed(&[start_of(&a, 1, "uptime")]);
        run.term.shows("STARTED").await;
        let (err_mark, out_mark) = (run.term.err.text().len(), run.mark());
        call_get_issue(&run).await;
        let err_lines = verbose_lines(&run, err_mark).await;
        assert!(!err_lines.is_empty());
        assert!(
            err_lines
                .iter()
                .all(|l| l.starts_with("          ") && l.contains("  mcp   loc ")),
            "{err_lines:?}"
        );
        let err_rows: usize = err_lines.iter().map(|l| l.chars().count().div_ceil(COLUMNS)).sum();
        // The own call of mcp_call is a call of its own: its STARTED row is a row of stdout after the one that waits.
        let out = run.since(out_mark);
        let out_rows = out
            .split('\n')
            .filter(|l| (l.contains("STARTED") || l.contains(" ok ")) && !l.contains(ESC))
            .count();
        run.feed(&[end_of(&a, 8, "uptime")]);
        let target = format!("A\r{ESC}[2K{} ", sid(&a));
        run.term.shows(&target).await;
        results.push((rows_up(&run.term.out.text(), &a), err_rows, out_rows, err_lines.len()));
        assert_eq!(run.term.stop().await.0, Ok(0));
    }
    let (apart, same) = (&results[0], &results[1]);
    assert_eq!(apart.0, [1 + apart.2], "the rows of the other terminal do not count");
    assert_eq!(
        same.0,
        [1 + same.2 + same.1],
        "every wrapped row of the same terminal counts"
    );
    assert!(same.1 > same.3, "some line wrapped");
}

#[tokio::test(flavor = "multi_thread")]
async fn lines_of_v_have_a_blank_id_column_and_the_calls_show_their_call_id() {
    let run = begin_mcp(Shape::default()).await;
    call_get_issue(&run).await;
    call_get_issue(&run).await;
    let said = |term: &Term| {
        let text = term.err.text();
        let lines = text
            .split('\n')
            .filter(|l| l.contains("  mcp   loc") && l.contains("tools/call"));
        lines.map(str::to_owned).collect::<Vec<_>>()
    };
    run.term.until("two lines of -v", |term| said(term).len() == 2).await;
    for line in said(&run.term) {
        assert!(
            line.starts_with("          ") && line[10..].contains("  mcp   loc "),
            "{line}"
        );
    }
    let call_rows = |term: &Term| {
        let text = term.out.text();
        // As `^` of the JavaScript: a line begins after a carriage return too.
        let rows = text
            .split(['\n', '\r'])
            .filter(|l| l.contains("  mcp   loc") && l.contains("STARTED"));
        rows.map(|l| l[..8].to_owned()).collect::<Vec<_>>()
    };
    run.term
        .until("two STARTED rows", |term| call_rows(term).len() == 2)
        .await;
    let mut shown = call_rows(&run.term);
    let log = run.world.log();
    let mut logged: Vec<String> = log
        .iter()
        .filter(|entry| entry["event"] == "call_start")
        .map(|entry| sid(entry["callId"].as_str().expect("a call id")).to_owned())
        .collect();
    shown.sort();
    logged.sort();
    assert_eq!(shown, logged, "the id shown is the start of the callId of the log");
    assert_ne!(shown[0], shown[1]);
    assert_eq!(run.term.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_call_id_is_in_the_log_and_never_with_the_agent() {
    let run = begin(Shape::default()).await;
    // The stand-in runs the command of a call in a shell of this machine.
    let env = env_of(&run.world, &[("KSPROXY_FAKE_SHELL", "1")]);
    let first = agent::call(&env, "ssh_exec", json!({"server": "web1", "command": "uptime"})).await;
    assert!(!first.is_error, "{}", first.text);
    let refused = agent::call(&env, "ssh_exec", json!({"server": "web1", "command": "reboot"})).await;
    assert!(refused.is_error);
    run.term.shows(&down(1)).await;
    run.term.shows("DENIED").await;
    let listed = agent::call(&env, "list_targets", json!({})).await;
    let answers = [&first.text, &refused.text, &listed.text];
    for text in answers {
        assert!(
            !text.contains("\"id\"") && !text.contains("STARTED") && !text.contains(ESC),
            "{text}"
        );
    }
    let log = run.world.log();
    assert!(log.len() >= 4);
    assert!(log.iter().all(|entry| entry.get("id").is_none()));
    // Every call that was decided has a callId, the refused one too; the agent never got it.
    let decided: Vec<&Value> = log.iter().filter(|entry| entry.get("tool").is_some()).collect();
    assert!(decided.iter().any(|entry| entry["decision"] == "refused"));
    for entry in &decided {
        let call = entry["callId"].as_str().expect("a call id");
        assert!(
            call.len() == 16 && call.bytes().all(|b| b.is_ascii_hexdigit()),
            "{call}"
        );
        assert!(
            answers
                .iter()
                .all(|text| !text.contains(sid(call)) && !text.contains("callId"))
        );
    }
    let session = js::stringify(&run.world.session().expect("a session"));
    assert!(!session.contains("\"id\":"));
    let md = std::fs::read_to_string(run.world.state("session/AGENT.md")).expect("the agent file");
    assert!(!md.contains("STARTED"));
    assert_eq!(run.term.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn two_projects_in_one_start_each_keep_their_own_call_id_in_their_own_row() {
    let world = World::new(&web());
    for who in ["shop", "ops"] {
        let host = format!("web1.{who}.example.com");
        project(
            &world,
            who,
            &json!({"ssh": [{"name": "web1", "host": host, "description": "web box",
            "allow": ["uptime", "cat *"]}]}),
        );
    }
    let env = env_of(&world, &[]);
    let term = launch_many(
        &env,
        &[Some("shop"), Some("ops")],
        false,
        all(),
        Shape::default(),
        |_, _| {},
    );
    term.until("both sessions", |t| {
        let out = t.out.text();
        ["shop", "ops"]
            .iter()
            .all(|name| out.contains(&format!("[{name}] Leave this running")))
    })
    .await;
    term.until("both READY rows", |t| t.out.text().matches("READY").count() == 2)
        .await;
    let log = |who: &str| world.state(&format!("p/{who}/logs/audit.log"));
    let (s, o) = (id16(), id16());
    feed(&log("shop"), &[start_of(&s, 1, "cat ss")]);
    term.shows("cat ss").await;
    feed(&log("ops"), &[start_of(&o, 2, "cat oo")]);
    term.shows("cat oo").await;
    feed(&log("ops"), &[end_of(&o, 3, "cat oo")]);
    term.shows(&down(1)).await;
    feed(&log("shop"), &[end_of(&s, 4, "cat ss")]);
    term.shows(&down(2)).await;
    let out = term.out.text();
    let lines: Vec<&str> = out.split(['\n', '\r']).collect();
    let row = |name: &str, status: &str| {
        let found = lines
            .iter()
            .find(|l| l.contains(&format!("  ssh   {name}/web1")) && l.contains(status));
        found.map(|l| l.replace(&format!("{ESC}[2K"), "")).expect("the row")
    };
    for line in lines.iter().filter(|l| l.contains("READY")) {
        assert!(line.starts_with("          "), "READY rows have no id: {line:?}");
    }
    for (name, call, up_by) in [("shop", &s, 2), ("ops", &o, 1)] {
        assert!(row(name, "STARTED").starts_with(sid(call)), "{out}");
        let result = format!("{ESC}[{up_by}A\r{ESC}[2K{}  ", sid(call));
        let tail = out.split(&result).nth(1).expect("the result in place");
        assert!(
            tail.split(ESC).next().expect("a row").contains(&format!("{name}/web1")),
            "{out}"
        );
    }
    assert_eq!(term.stop().await.0, Ok(0));
}
