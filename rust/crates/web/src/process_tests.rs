// test/web-process.test.js. A shell script stands for the page process; the real one is "Root".
use super::*;
use crate::testing::TempDir;
use ksp_base::answers;
use serde_json::json;
use std::time::Instant;
use tokio::sync::watch;

fn key() -> String {
    "ab".repeat(32)
}

fn ready_line(port: u32) -> String {
    format!("{{\"ready\":{{\"port\":{port},\"key\":\"{}\"}}}}", key())
}

fn env() -> Env {
    let pairs = [
        ("KSPROXY_CONFIG_DIR", "/cfg"),
        ("KSPROXY_STATE_DIR", "/st"),
        ("OTHER", "x"),
        ("PATH", "/bin"),
    ];
    pairs.into_iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

async fn open(script: &str, ready: Duration, stop: Option<Stop>) -> Result<(Page, mpsc::Receiver<PageEvent>), String> {
    open_with("/bin/sh", &["-c", script], &env(), ready, stop).await
}

async fn open_ok(script: &str) -> (Page, mpsc::Receiver<PageEvent>) {
    open(script, Duration::from_secs(30), None).await.unwrap()
}

fn failure(result: Result<(Page, mpsc::Receiver<PageEvent>), String>) -> String {
    result.err().unwrap()
}

// The next event as a value: its line, or "ended". None when no more can come.
async fn next(events: &mut mpsc::Receiver<PageEvent>) -> Option<Value> {
    let event = tokio::time::timeout(Duration::from_secs(30), events.recv())
        .await
        .unwrap();
    event.map(|event| match event {
        PageEvent::Line(line) => Value::Object(line),
        PageEvent::Ended => json!("ended"),
    })
}

fn alive(pid: i32) -> bool {
    ksp_base::session::pid_alive(pid)
}

// The pid that a script writes to a file, once it is there.
async fn pid_in(file: &str) -> i32 {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        if let Ok(text) = std::fs::read_to_string(file)
            && let Some(line) = text.strip_suffix('\n')
        {
            return line.parse().unwrap();
        }
        assert!(Instant::now() < end, "no pid");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

// Waits until the process is gone.
async fn gone(pid: i32) {
    let end = Instant::now() + Duration::from_secs(30);
    while alive(pid) {
        assert!(Instant::now() < end, "still there");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[test]
fn answers_as_node() {
    answers::check("web.process", "pageEnv", |a| {
        let env: Env = a[0]
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_owned()))
            .collect();
        // The answer has the names in the order of the list.
        let kept = page_env(&env);
        let kept = PAGE_ENV
            .iter()
            .filter_map(|name| Some(((*name).to_string(), kept.get(*name)?.clone().into())));
        Ok(Value::Object(kept.collect()))
    });
    answers::check("web.process", "parseLine", |a| {
        Ok(parse_line(a[0].as_str().ok_or("not text")?).map_or(Value::Null, Value::Object))
    });
}

#[test]
fn the_defaults() {
    assert_eq!((READY.as_millis(), MAX_WAITING, MAX_LINE), (5000, 65536, 65536));
    assert_eq!(
        PAGE_ENV,
        [
            "HOME",
            "KSPROXY_CONFIG_DIR",
            "XDG_CONFIG_HOME",
            "KSPROXY_STATE_DIR",
            "TZ"
        ]
    );
}

#[test]
fn whole_lines_across_chunks_and_a_line_that_is_too_long_is_dropped_whole() {
    let mut lines = Lines::new(5);
    let mut got = Vec::new();
    for chunk in ["ab", "c\n12345\n", "toolong", "stillpart\nok\n123456\nend", "\n"] {
        lines.take(chunk.as_bytes(), &mut |line| got.push(line.to_string()));
    }
    assert_eq!(got, ["abc", "12345", "ok", "end"]);
    // The length is that of JavaScript, and a character may come in two pieces.
    let mut got = Vec::new();
    let mut lines = Lines::new(5);
    for byte in "ééééé\néééééé\n😀😀a\n😀😀😀\n".as_bytes() {
        lines.take(&[*byte], &mut |line| got.push(line.to_string()));
    }
    assert_eq!(got, ["ééééé", "😀😀a"]);
    // A long line without an end is not kept.
    let mut got = Vec::new();
    let mut lines = Lines::new(5);
    for chunk in ["x".repeat(100), "y".repeat(100), "\nok\n".to_string()] {
        lines.take(chunk.as_bytes(), &mut |line| got.push(line.to_string()));
    }
    assert_eq!(got, ["ok"]);
}

#[test]
fn a_line_is_a_plain_object_or_none() {
    assert_eq!(parse_line("{\"a\":1}").map(Value::Object), Some(json!({"a": 1})));
    for text in ["", "x", "[1]", "null", "3", "\"s\""] {
        assert!(parse_line(text).is_none(), "{text}");
    }
}

#[tokio::test]
async fn ready_then_the_address_in_a_group_of_its_own_with_the_five_variables_and_the_part() {
    let dir = TempDir::new();
    let (seen, pid) = (dir.join("env"), dir.join("pid"));
    // The script tells its variables and whether it leads a process group, then waits for the end of its input.
    let script = format!(
        "echo $$ > {pid}; export -p > {seen}; kill -0 -$$ && echo leads >> {seen}; echo '{}'; while read -r line; do :; done",
        ready_line(52144)
    );
    let (page, events) = open_ok(&script).await;
    assert_eq!(page.address(), format!("http://127.0.0.1:52144/#k={}", key()));
    let text = std::fs::read_to_string(&seen).unwrap();
    for name in ["KSPROXY_CONFIG_DIR", "KSPROXY_STATE_DIR", "KSPROXY_PART"] {
        assert!(text.contains(name), "{name}");
    }
    assert!(text.contains("page") && text.contains("leads"), "{text}");
    assert!(!text.contains("OTHER"));
    let pid = pid_in(&pid).await;
    assert!(alive(pid));
    drop(page);
    drop(events);
    gone(pid).await;
}

#[tokio::test]
async fn a_program_that_cannot_start_and_one_that_ends_before_its_address() {
    let result = open_with("/nonexistent/page", &[], &env(), READY, None).await;
    assert_eq!(failure(result), "the page process did not start");
    assert_eq!(
        failure(open("exit 1", Duration::from_secs(30), None).await),
        "the page process ended"
    );
}

#[tokio::test]
async fn no_address_within_the_time_the_page_is_killed() {
    let dir = TempDir::new();
    let pid = dir.join("pid");
    let script = format!("echo $$ > {pid}; while read -r line; do :; done");
    let began = Instant::now();
    assert_eq!(
        failure(open(&script, Duration::from_millis(1000), None).await),
        "no address within 1 s"
    );
    assert!(began.elapsed() >= Duration::from_millis(1000));
}

#[tokio::test]
async fn a_stop_ends_the_wait_and_so_does_a_dropped_wait() {
    let dir = TempDir::new();
    let waits = |name: &str| {
        (
            dir.join(name),
            format!("echo $$ > {}; while read -r line; do :; done", dir.join(name)),
        )
    };
    let (file, script) = waits("stopped");
    let (stop, stopped) = watch::channel(false);
    let asked = tokio::spawn(async move { failure(open(&script, Duration::from_secs(30), Some(stopped)).await) });
    let pid = pid_in(&file).await;
    stop.send(true).unwrap();
    assert_eq!(asked.await.unwrap(), "a stop was asked");
    gone(pid).await;
    // A stop that is true already.
    let early = open(
        "while read -r line; do :; done",
        Duration::from_secs(30),
        Some(watch::channel(true).1),
    )
    .await;
    assert_eq!(failure(early), "a stop was asked");
    let (file, script) = waits("dropped");
    let task = tokio::spawn(async move {
        let _page = open(&script, Duration::from_secs(30), None).await;
    });
    let pid = pid_in(&file).await;
    task.abort();
    gone(pid).await;
}

#[tokio::test]
async fn only_a_well_formed_ready_line_counts_and_later_lines_go_to_the_events() {
    let bad = [
        "x".to_string(),
        "{\"ready\":null}".into(),
        "{\"ready\":1}".into(),
        ready_line(0),
        ready_line(65536),
        "{\"ready\":{\"port\":9,\"key\":\"abc\"}}".into(),
        "{\"before\":1}".into(),
    ];
    let mut script: String = bad.iter().map(|line| format!("echo '{line}'; ")).collect();
    script += &format!(
        "echo '{}'; echo '{{\"after\":1}}'; echo 'x'; echo '[1]'; echo '{{\"stop\":true}}'; exit 0",
        ready_line(65535)
    );
    let (page, mut events) = open_ok(&script).await;
    assert_eq!(page.address(), format!("http://127.0.0.1:65535/#k={}", key()));
    // Each line, then the end once.
    assert_eq!(next(&mut events).await, Some(json!({"after": 1})));
    assert_eq!(next(&mut events).await, Some(json!({"stop": true})));
    assert_eq!(next(&mut events).await, Some(json!("ended")));
    assert_eq!(next(&mut events).await, None);
}

#[tokio::test]
async fn a_page_that_ends_is_told_although_another_process_holds_its_output() {
    let script = format!("echo '{}'; /bin/sleep 20 & echo '{{\"a\":1}}'; exit 0", ready_line(9));
    let (_page, mut events) = open_ok(&script).await;
    let began = Instant::now();
    assert_eq!(next(&mut events).await, Some(json!({"a": 1})));
    assert_eq!(next(&mut events).await, Some(json!("ended")));
    assert!(began.elapsed() < Duration::from_secs(15));
}

#[tokio::test]
async fn send_writes_one_line_and_what_is_too_long_is_dropped_and_nothing_after_the_end() {
    let script = format!(
        "echo '{}'; while read -r line; do echo \"{{\\\"got\\\":$line}}\"; done",
        ready_line(9)
    );
    let (page, mut events) = open_ok(&script).await;
    page.send(&json!({"project": "shop"}));
    page.send(&json!({"long": "x".repeat(MAX_LINE)}));
    page.send(&json!({"stopping": true}));
    assert_eq!(next(&mut events).await, Some(json!({"got": {"project": "shop"}})));
    assert_eq!(next(&mut events).await, Some(json!({"got": {"stopping": true}})));
    page.close();
    page.send(&json!({"late": 1}));
    // Closed: no line and no end comes.
    assert_eq!(next(&mut events).await, None);
}

#[tokio::test]
async fn a_page_that_takes_nothing_is_ended_once_64_kib_wait() {
    let dir = TempDir::new();
    let pid = dir.join("pid");
    let script = format!("echo $$ > {pid}; echo '{}'; exec /bin/sleep 30", ready_line(9));
    let (page, mut events) = open_ok(&script).await;
    let pid = pid_in(&pid).await;
    let line = json!({"text": "y".repeat(30 * 1024)});
    for _ in 0..20 {
        page.send(&line);
    }
    gone(pid).await;
    assert_eq!(next(&mut events).await, None);
}

#[tokio::test]
async fn the_reasons_before_any_process() {
    let env = |config: &str, state: &str| -> Env {
        [
            ("KSPROXY_CONFIG_DIR".to_string(), config.to_string()),
            ("KSPROXY_STATE_DIR".to_string(), state.to_string()),
        ]
        .into()
    };
    assert_eq!(
        failure(open_page(&env("/s/vault/c", "/s"), None).await),
        "the store would be readable"
    );
    assert_eq!(
        failure(open_page(&env("/a,b", "/st"), None).await),
        "a folder name holds a comma or a star"
    );
}

// A page that reads at once: it says so after `count` lines, and reads on.
fn reads(count: usize) -> String {
    format!(
        "echo '{}'; n=0; while [ $n -lt {count} ]; do read -r line; n=$((n+1)); done; echo '{{\"read\":{count}}}'; exec /bin/cat >/dev/null",
        ready_line(9)
    )
}

// As Node, only what the pipe did not take at once counts as waiting. The sizes pass 64 KiB in all, and stay below it
// by what a pipe of 16 KiB takes, the smallest of a Mac.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_burst_of_more_than_64_kib_does_not_end_a_page_that_reads() {
    // {"text":"…"}: 11 bytes and the text; with its end the longest line is one byte more than may wait.
    let longest = "y".repeat(MAX_LINE - 11);
    let bursts: [(usize, String); 4] = [
        (10, "y".repeat(7500)),
        (1, longest),
        (1, "日".repeat(25_000)),
        (1000, "y".repeat(68)),
    ];
    for (count, text) in bursts {
        let (page, mut events) = open_ok(&reads(count)).await;
        let line = json!({ "text": text });
        for _ in 0..count {
            page.send(&line);
        }
        assert_eq!(next(&mut events).await, Some(json!({ "read": count })), "{count} lines");
    }
}

// What the pipe takes later counts no more: many bursts, one after the other.
#[tokio::test]
async fn bursts_that_the_page_has_read_do_not_add_up() {
    let script = format!(
        "echo '{}'; while :; do n=0; while [ $n -lt 10 ]; do read -r line || exit 0; n=$((n+1)); done; echo '{{\"read\":10}}'; done",
        ready_line(9)
    );
    let (page, mut events) = open_ok(&script).await;
    let line = json!({"text": "y".repeat(9000)});
    for round in 0..5 {
        for _ in 0..10 {
            page.send(&line);
        }
        assert_eq!(next(&mut events).await, Some(json!({"read": 10})), "round {round}");
    }
}

// A page that floods and is dropped while nobody takes its events: it is waited for all the same.
#[tokio::test]
async fn a_dropped_page_that_flooded_is_reaped_although_its_events_are_not_taken() {
    let dir = TempDir::new();
    let file = dir.join("pid");
    let script = format!(
        "echo $$ > {file}; echo '{}'; while :; do echo '{{\"a\":1}}'; done",
        ready_line(9)
    );
    let (page, events) = open_ok(&script).await;
    let pid = pid_in(&file).await;
    let full = Instant::now() + Duration::from_secs(30);
    while events.len() < WAITING_EVENTS {
        assert!(Instant::now() < full, "no flood");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // Time for the reader to wait at the full queue.
    tokio::time::sleep(Duration::from_millis(100)).await;
    drop(page);
    // A process that was not waited for is still there for kill(pid, 0).
    let end = Instant::now() + Duration::from_secs(30);
    // SAFETY: kill takes two numbers; signal 0 sends nothing.
    while unsafe { libc::kill(pid, 0) } == 0 {
        assert!(Instant::now() < end, "not reaped");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    drop(events);
}

#[test]
fn a_line_of_three_bytes_for_each_of_the_most_characters_fits() {
    let mut lines = Lines::new(5);
    let mut got = Vec::new();
    lines.take("€€€€€\n".as_bytes(), &mut |line| got.push(line.to_string()));
    assert_eq!(got, ["€€€€€"]);
}

#[tokio::test]
async fn a_key_with_one_character_that_is_not_hex_is_no_address() {
    let bad = format!("{{\"ready\":{{\"port\":9,\"key\":\"g{}\"}}}}", "a".repeat(63));
    let script = format!("echo '{bad}'; echo '{}'; exec /bin/sleep 30", ready_line(10));
    let (page, _events) = open_ok(&script).await;
    assert!(page.address().starts_with("http://127.0.0.1:10/"), "{}", page.address());
}

#[tokio::test]
async fn a_line_of_exactly_max_line_is_sent() {
    let script = format!(
        "echo '{}'; read -r line; echo \"{{\\\"got\\\":${{#line}}}}\"",
        ready_line(9)
    );
    let (page, mut events) = open_ok(&script).await;
    let around = js::stringify(&json!({"a": ""})).len();
    // One more is not sent at all: the first line that the page reads is the next one.
    page.send(&json!({"a": "x".repeat(MAX_LINE - around + 1)}));
    page.send(&json!({"a": "x".repeat(MAX_LINE - around)}));
    assert_eq!(next(&mut events).await, Some(json!({"got": MAX_LINE})));
}

#[tokio::test]
async fn a_page_that_does_not_read_its_input_is_killed_when_dropped() {
    let dir = TempDir::new();
    let pid = dir.join("pid");
    let script = format!("echo $$ > {pid}; echo '{}'; exec /bin/sleep 600", ready_line(9));
    let (page, _events) = open_ok(&script).await;
    let pid = pid_in(&pid).await;
    drop(page);
    gone(pid).await;
}

// The list of the programs belongs to the whole process, so it is tried in one of its own.
const LISTED: &str = "KSP_LISTED_TEST";

#[tokio::test]
async fn the_page_is_in_the_list_of_programs_with_its_group_until_it_is_gone() {
    if std::env::var_os(LISTED).is_none() {
        let this = std::env::current_exe().unwrap();
        let mut env = Env::from_process();
        env.insert(LISTED.into(), "1".into());
        let mut command = exec::command(this.to_str().unwrap(), &env);
        let name = "process::tests::the_page_is_in_the_list_of_programs_with_its_group_until_it_is_gone";
        command.args(["--exact", name]);
        let done = started::spawn_alone(|| command.output()).unwrap();
        assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stdout));
        return;
    }
    let dir = TempDir::new();
    let state: Env = [("KSPROXY_STATE_DIR".to_owned(), dir.join("state"))].into();
    let _list = started::open_list(&state).unwrap();
    let script = format!("echo '{}'; exec /bin/sleep 600", ready_line(9));
    let (page, _events) = open_ok(&script).await;
    let listed = || -> Vec<Value> {
        let Ok(files) = std::fs::read_dir(dir.join("state/started")) else {
            return Vec::new();
        };
        files
            .filter_map(|file| js::parse(&std::fs::read_to_string(file.ok()?.path()).ok()?).ok())
            .flat_map(|list| list["programs"].as_array().cloned().unwrap_or_default())
            .collect()
    };
    let programs = listed();
    assert_eq!(programs.len(), 1, "{programs:?}");
    assert_eq!(programs[0]["group"], true);
    drop(page);
    let end = Instant::now() + Duration::from_secs(30);
    while !listed().is_empty() {
        assert!(Instant::now() < end, "still listed");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_key_in_capitals_is_no_address() {
    let bad = format!("{{\"ready\":{{\"port\":9,\"key\":\"{}\"}}}}", "AB".repeat(32));
    let script = format!("echo '{bad}'; echo '{}'; exec /bin/sleep 30", ready_line(10));
    let (page, _events) = open_ok(&script).await;
    assert!(page.address().starts_with("http://127.0.0.1:10/"), "{}", page.address());
}

// What the page writes there could name a path, and it goes nowhere. Linux says where a descriptor leads. readlink is
// in /usr/bin, where the folders of a Mac have it too (mac-tmp.sh).
#[cfg(target_os = "linux")]
#[tokio::test]
async fn the_standard_error_of_the_page_goes_nowhere() {
    let script = format!(
        "to=$(/usr/bin/readlink /proc/$$/fd/2); echo '{}'; echo \"{{\\\"to\\\":\\\"$to\\\"}}\"; exec /bin/sleep 30",
        ready_line(9)
    );
    let (_page, mut events) = open_ok(&script).await;
    assert_eq!(next(&mut events).await, Some(json!({"to": "/dev/null"})));
}
