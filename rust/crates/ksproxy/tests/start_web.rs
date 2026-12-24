//! test/start-web.test.js at the program: the page of `start --view` is the real page process.

#[path = "../../start/tests/support/ports.rs"]
mod pick;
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

// test/start-web-secrets.test.js: an ssh login with a saved password, its name and source and never the password, also
// after a reconnect.
#[test]
fn the_page_hears_the_name_of_a_saved_ssh_password_and_never_the_password() {
    let mut world = World::new(
        r#"{"ssh":[{"name":"web1","host":"web1.example.com","passwordEnv":"WEB1_PASSWORD","allow":["uptime"]}]}"#,
    );
    let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../test/fixtures");
    let path = std::env::var("PATH").unwrap();
    for (name, value) in [
        ("PATH", path),
        ("KSPROXY_SSH", format!("{fixtures}/fake-ssh.js")),
        ("WEB1_PASSWORD", "zzmarker-password".to_owned()),
        ("KSPROXY_FAKE_SSH_ASK", "password".to_owned()),
        ("KSPROXY_FAKE_SSH_ASK_PASSWORD", "zzmarker-password".to_owned()),
    ] {
        world.env.insert(name.into(), value);
    }
    let mut start = Start::new(&world, &["start", "--all", "--view"]);
    let (port, key) = start.page();
    until(&start, "1 target: 1 up");
    let picture = get(port, "/api/stream", &key, "WEB1_PASSWORD");
    assert!(picture.contains("\"env\""), "{picture}");
    assert!(!picture.contains("zzmarker"), "{picture}");
    let mut again = exec::command(env!("CARGO_BIN_EXE_ksproxy"), &world.env);
    again.args(["reconnect", "web1"]).stdin(std::process::Stdio::null());
    let done = again.output().unwrap();
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    let picture = get(port, "/api/stream", &key, "WEB1_PASSWORD");
    assert!(!picture.contains("zzmarker"), "{picture}");
    start.stop();
}

// Each project of a start of several tells the names of its secrets.
#[test]
fn the_page_hears_the_secrets_of_every_project() {
    let of = |variable: &str| {
        format!(
            r#"{{"command":[{{"name":"tool","program":"/bin/echo","allow":["hello"],"env":{{"TOKEN":{{"from":"env","key":"{variable}"}}}}}}]}}"#
        )
    };
    let mut world = World::new(&of("ZZ_OWN"));
    std::fs::create_dir_all(format!("{}/c/projects", world.folder)).unwrap();
    std::fs::write(format!("{}/c/projects/shop.json", world.folder), of("ZZ_SHOP")).unwrap();
    for name in ["ZZ_OWN", "ZZ_SHOP"] {
        world.env.insert(name.into(), "zzmarker-value".into());
    }
    let mut start = Start::new(&world, &["start", "--all", "--view", "--all-projects"]);
    let (port, key) = start.page();
    until(&start, "2 targets: 2 up");
    let picture = get(port, "/api/stream", &key, "ZZ_SHOP");
    let picture = if picture.contains("ZZ_OWN") {
        picture
    } else {
        get(port, "/api/stream", &key, "ZZ_OWN")
    };
    assert!(!picture.contains("zzmarker"), "{picture}");
    start.stop();
}

// The line of the page is for the owner: with a log format it stays on standard error.
#[test]
fn with_a_log_format_the_line_of_the_page_stays_on_standard_error() {
    let world = World::new(TOOL);
    let mut start = Start::new(&world, &["start", "--all", "--view", "--log-format", "json"]);
    let _ = start.page();
    start.stop();
    let said = start.said();
    assert_eq!(said.matches("Web page: ").count(), 1, "{said}");
}

// The keychain stand-in is that of Linux.
#[cfg(target_os = "linux")]
mod with_the_store {
    use std::sync::Arc;

    use ksp_base::exec;
    use ksp_base::opening_line::Exclusive;
    use ksp_base::traits::{Boxed, OwnerTerminal, Stop, Turn};
    use ksp_secrets::vault_access::VaultAccess;

    use super::web::{Start, World, get};
    use super::{pick, until};

    // The store under a keychain asks nothing.
    struct NoQuestions;

    impl Exclusive for NoQuestions {
        fn run<'a>(&'a self, work: Box<dyn FnOnce(bool) + Send + 'a>) -> Boxed<'a, ()> {
            Box::pin(async move { work(false) })
        }
    }

    impl OwnerTerminal for NoQuestions {
        fn can_ask(&self) -> bool {
            false
        }
        fn exclusive(&self, _: bool) -> Boxed<'_, Box<dyn Turn + '_>> {
            unreachable!("no question")
        }
        fn note(&self, _: &str) {}
        fn ctrl_c_cancels<'a>(
            &'a self,
            _: Option<Stop>,
            _: Option<Arc<dyn Fn() + Send + Sync>>,
            work: Boxed<'a, ()>,
        ) -> Boxed<'a, ()> {
            work
        }
        fn stop(&self) {}
        fn stopped(&self) -> bool {
            false
        }
    }

    // A port of the owner with a saved password: its reconnect tells the page where the password came from. The name is in
    // no source at the start and in the store at the reconnect.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_port_of_the_owner_tells_the_source_of_its_password_at_a_reconnect() {
        let service = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let to = service.local_addr().unwrap().port();
        let local = pick::free_port();
        let mut world = World::new(&format!(
            r#"{{"command":[{{"name":"tool","program":"/bin/echo","allow":["hello"]}}],"portforwards":{{"ssh":[{{"name":"admin-ui","to":"db1.example.com:5433","host":"bastion1","localPort":{local},"passwordEnv":"PF_PASSWORD"}}]}}}}"#
        ));
        let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../test/fixtures");
        for (name, value) in [
            ("PATH", std::env::var("PATH").unwrap()),
            ("KSPROXY_SSH", format!("{fixtures}/fake-ssh.js")),
            ("KSPROXY_FAKE_SSH_STREAM_PORT", to.to_string()),
            ("KSPROXY_FAKE_SSH_ASK", "password".to_owned()),
            ("KSPROXY_FAKE_SSH_ASK_PASSWORD", "zzmarker-password".to_owned()),
            ("KSPROXY_HEALTH_MS", "600000".to_owned()),
            ("KSPROXY_SECRET_TOOL", format!("{fixtures}/fake-secret-tool.js")),
            ("FAKE_KEYCHAIN_FILE", format!("{}/keychain.json", world.folder)),
            ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus".to_owned()),
        ] {
            world.env.insert(name.into(), value);
        }
        let mut start = Start::new(&world, &["start", "--all", "--view"]);
        let (port, key) = start.page();
        until(&start, "1 port: 1 skipped");
        let picture = get(port, "/api/stream", &key, "\"secrets\"");
        assert!(!picture.contains("\"store\""), "{picture}");
        let store = VaultAccess::new(world.env.clone(), Arc::new(NoQuestions)).unwrap();
        let value = serde_json::json!("zzmarker-password");
        store.write("secret", "PF_PASSWORD", &value).await.unwrap();
        let mut again = exec::command(env!("CARGO_BIN_EXE_ksproxy"), &world.env);
        again.args(["reconnect", "admin-ui"]).stdin(std::process::Stdio::null());
        let done = again.output().unwrap();
        assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
        let picture = get(port, "/api/stream", &key, "\"source\":\"store\"");
        assert!(!picture.contains("zzmarker"), "{picture}");
        start.stop();
    }
}
