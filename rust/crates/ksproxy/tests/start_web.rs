//! test/start-web.test.js at the program: the page of `start --view` is the real page process.

mod web;

use std::io::{Read, Write};
use std::net::TcpStream;

use ksp_base::exec;
use web::{Start, World, get, wait};

const TOOL: &str = r#"{"command":[{"name":"tool","program":"/bin/echo","allow":["hello"]}]}"#;

fn gone(port: u16) -> bool {
    wait(|| TcpStream::connect(("127.0.0.1", port)).is_err().then_some(())).is_some()
}

fn until(start: &Start, wanted: &str) {
    wait(|| start.said().contains(wanted).then_some(()))
        .unwrap_or_else(|| panic!("waited for {wanted}: {}", start.said()));
}

#[test]
fn the_line_of_the_page_comes_before_the_first_target_and_the_page_ends_with_start() {
    let world = World::new(TOOL);
    let mut start = Start::new(&world, &["start", "--all", "--view"]);
    let (port, key) = start.page();
    until(&start, "1 target: 1 up");
    let said = start.said();
    let line = said.find("Web page: ").expect("the line");
    assert!(line < said.find("tool").expect("a target"), "{said}");
    assert!(said.contains("(only on this machine, ends with this start)"), "{said}");
    assert_eq!(said.matches("Web page: ").count(), 1);
    let picture = get(port, "/api/stream", &key, "\"tool\"");
    assert!(picture.contains("default"), "{picture}");
    start.stop();
    assert!(gone(port), "the page outlived start");
}

#[test]
fn an_early_end_ends_the_page() {
    let world = World::new(r#"{"ssh":[{"name":"web1","host":"web1.example.com","allow":["uptime"]}]}"#);
    let mut start = Start::new(&world, &["start", "--all", "--view"]);
    let (port, _) = start.page();
    until(&start, "nothing could be opened");
    assert!(wait(|| start.child.try_wait().unwrap()).is_some_and(|status| status.code() == Some(1)));
    assert!(gone(port), "the page outlived start");
}

#[test]
fn a_page_that_cannot_start_is_one_warn_and_start_goes_on() {
    let mut world = World::new(TOOL);
    // A folder that the page process cannot be kept out of.
    let state = format!("{}/s,x", world.folder);
    world.env.insert("KSPROXY_STATE_DIR".into(), state);
    let mut start = Start::new(&world, &["start", "--all", "--view"]);
    until(&start, "1 target: 1 up");
    let said = start.said();
    let warn = "WARN the web page could not start: a folder name holds a comma or a star";
    assert_eq!(said.matches(warn).count(), 1, "{said}");
    assert!(!said.contains("Web page: "), "{said}");
    start.stop();
}

// The processes that `parent` has now.
fn children(parent: u32) -> Vec<i32> {
    let env = std::env::vars().collect();
    let (_, out) = exec::run_sync(
        "ps",
        &["-A", "-o", "pid=,ppid="],
        &env,
        std::time::Duration::from_secs(30),
    )
    .expect("ps");
    let text = String::from_utf8_lossy(&out).into_owned();
    text.lines()
        .filter_map(|line| {
            let mut words = ksp_base::js::split_space(line)
                .into_iter()
                .filter(|word| !word.is_empty());
            let pid = words.next()?.parse().ok()?;
            (words.next()?.parse::<u32>().ok()? == parent).then_some(pid)
        })
        .collect()
}

#[test]
fn a_page_that_ends_by_itself_is_one_warn_and_start_goes_on() {
    let world = World::new(TOOL);
    let mut start = Start::new(&world, &["start", "--all", "--view"]);
    let (port, _) = start.page();
    until(&start, "1 target: 1 up");
    let pages = children(start.child.id());
    assert_eq!(pages.len(), 1, "the page alone: {pages:?}");
    // SAFETY: the page that the start of this test began.
    unsafe { libc::kill(pages[0], libc::SIGKILL) };
    until(&start, "WARN the web page has ended");
    assert!(gone(port));
    assert!(start.child.try_wait().unwrap().is_none(), "start runs on");
    start.stop();
    let said = start.said();
    assert_eq!(said.matches("WARN the web page has ended").count(), 1, "{said}");
}

#[test]
fn without_view_nothing_is_said_of_a_page() {
    let world = World::new(TOOL);
    let mut start = Start::new(&world, &["start", "--all"]);
    until(&start, "1 target: 1 up");
    start.stop();
    let said = start.said();
    assert!(!said.contains("Web page") && !said.contains("web page"), "{said}");
}

// Where a secret came from is told to the page, never its value.
#[test]
fn the_page_hears_the_names_and_the_sources_of_the_secrets() {
    let mut world = World::new(
        r#"{"command":[{"name":"tool","program":"/bin/echo","allow":["hello"],"env":{"TOKEN":{"from":"env","key":"ZZ_TOKEN"}}}]}"#,
    );
    world.env.insert("ZZ_TOKEN".into(), "zzmarker-value".into());
    let mut start = Start::new(&world, &["start", "--all", "--view"]);
    let (port, key) = start.page();
    until(&start, "1 target: 1 up");
    let picture = get(port, "/api/stream", &key, "ZZ_TOKEN");
    assert!(picture.contains("\"env\""), "{picture}");
    assert!(!picture.contains("zzmarker-value"), "{picture}");
    start.stop();
}

// One test of the rules as the page sends it, and its answer.
fn ask(port: u16, key: &str, body: &str) -> String {
    let mut socket = TcpStream::connect(("127.0.0.1", port)).unwrap();
    socket.set_read_timeout(Some(web::LIMIT)).unwrap();
    let text = format!(
        "POST /api/test HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {key}\r\n\
         Origin: http://127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    socket.write_all(text.as_bytes()).unwrap();
    let mut got = String::new();
    socket.read_to_string(&mut got).ok();
    got
}

// The rules of the targets of this start answer the tester of its page.
#[test]
fn a_rule_test_of_the_page_is_answered_by_start() {
    let world = World::new(TOOL);
    let mut start = Start::new(&world, &["start", "--all", "--view"]);
    let (port, key) = start.page();
    until(&start, "1 target: 1 up");
    let body =
        |words: &str| format!(r#"{{"mode":"try","project":"default","kind":"cmd","name":"tool","input":"{words}"}}"#);
    let allowed = ask(port, &key, &body("hello"));
    assert!(
        allowed.contains("\"ok\":true") && allowed.contains("allow"),
        "{allowed}"
    );
    let refused = ask(port, &key, &body("goodbye"));
    assert!(
        refused.contains("\"ok\":true") && refused.contains("refuse"),
        "{refused}"
    );
    assert_ne!(allowed, refused);
    start.stop();
}

// An open tab of the page, read until the page is gone: what it was told.
fn tab(port: u16, key: &str) -> std::thread::JoinHandle<String> {
    let mut socket = TcpStream::connect(("127.0.0.1", port)).unwrap();
    socket.set_read_timeout(Some(web::LIMIT)).unwrap();
    let text = format!("GET /api/stream HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {key}\r\n\r\n");
    socket.write_all(text.as_bytes()).unwrap();
    // The picture is there before anything is asked of start.
    let mut first = [0; 64];
    socket.read_exact(&mut first).unwrap();
    std::thread::spawn(move || {
        let mut got = Vec::new();
        socket.read_to_end(&mut got).ok();
        String::from_utf8_lossy(&got).into_owned()
    })
}

// An open tab hears that start ends before its connection closes, once also where several projects end.
#[test]
fn an_open_tab_is_told_that_start_stops() {
    for several in [false, true] {
        let world = World::new(TOOL);
        let mut words = vec!["start", "--all", "--view"];
        if several {
            std::fs::create_dir_all(format!("{}/c/projects", world.folder)).unwrap();
            std::fs::write(format!("{}/c/projects/shop.json", world.folder), TOOL).unwrap();
            words.push("--all-projects");
        }
        let mut start = Start::new(&world, &words);
        let (port, key) = start.page();
        until(&start, if several { "2 targets: 2 up" } else { "1 target: 1 up" });
        let tab = tab(port, &key);
        start.stop();
        let told = tab.join().unwrap();
        assert_eq!(told.matches("\"stopping\":true").count(), 1, "{several}: {told}");
    }
}
